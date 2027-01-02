// Words chosen on a PDF's page with a mouse (`adapters/pdfWords.ts`, by textglide), in a real browser on the viewer built
// by Vite as the app builds it. Checked by behaviour:
//
//   - read: a drag down one column of two takes that column alone and says one quote; double click takes a word; Copy
//     gives the same words, a field's Copy stays its own; words stay chosen through a zoom and go with a page turned,
//     another file, Escape (once, before anything around the view hears it) and a press off the page; Select all is
//     this page's and says no quote; a browser's own choice made after takes over; a click elsewhere in the app lets
//     the words go, one on the file's own bar, a right-click and a zoom keep them;
//   - Notes open: off the words a click pins and a drag boxes, on them a drag quotes, a pin opens its note; the words a
//     note is on are never boxed: they stay blue while it is written, are tinted line by line once nothing chooses them,
//     and go once it is placed; a region and Compare's change keep their box;
//   - Compare: words chosen on one side let the other's go, and Copy gives the last;
//   - edited: Highlight, Underline and Strike mark once, line by line, Select raises the words bar, the Pen, Box and
//     Redact choose nothing (Select all neither), and a tool of theirs lets the words go;
//   - a finger's device never loads textglide, and still confirms with the bar's button; nor does an iPad with a
//     trackpad; on a touch laptop, which does, a finger's tap still puts a text box down, lets a finger's words go and
//     takes the keys from a field; nothing is left listening once a view is gone.
//
// In Firefox the same drags are the browser's own: the tests that ask for textglide are skipped there, and one asks that
// it is absent.
//
//   CHROME=… node --test test/pdf-words-browser.test.mjs
//   PLAYWRIGHT_DIR=… BROWSER=webkit node --test test/pdf-words-browser.test.mjs     (or BROWSER=firefox)

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { columnsPdf, samplePdf } from "./pdf-fixtures.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { requestPath, sendFile } from "./static-files-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const J = JSON.stringify;
const FIREFOX = BROWSER === "firefox";
const glides = { skip: FIREFOX && "Firefox keeps its own choice of words" };

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};
document.body.insertAdjacentHTML("afterbegin", sprite);
const AGENT = { kind: "thread", thread: "thr_a" };
const d = { id: "del_pdf", name: "Harbour report.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 1, head_revision: "rev_1", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 } as any;
const rev = (id: string) => ({ id, deliverable: "del_pdf", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "Drafted", created_at: 0, byte_size: 1000 }) as any;
const View = pdfAdapter.Component as any;
const w = window as any;
/** The viewer alone, \`panes\` of it side by side: what it says is kept in \`__said\`. */
const read = (o: any = {}) => {
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;inset:0 0 60px 0;display:flex;background:var(--u-ground);color:var(--u-text)";
  document.body.append(host);
  w.__said = [];
  const [file, setFile] = createSignal(o.file ?? "columns");
  const [placement, setPlacement] = createSignal(o.placement ?? "fullpage");
  // The surface's own state: the place chosen (\`holds\`: what the viewer says is kept, as the surface keeps it), Notes.
  const [active, setActive] = createSignal(o.active ?? null);
  const [notesOpen, setNotesOpen] = createSignal(!!o.notesOpen);
  w.__setActive = setActive;
  w.__setNotesOpen = setNotesOpen;
  w.__setFile = setFile;
  w.__setPlacement = setPlacement;
  const dispose = render(() => Array.from({ length: o.panes ?? 1 }, (_, i) => (
    <div class="t-pane" style="flex:1;min-width:0;display:grid;height:100%">
      <View deliverable={d} revision={rev("rev_" + file() + i)} fileUrl={"/f/" + file() + ".pdf?" + i} placement={placement()} theme="light" dimPaper={false} readOnly={!!o.readOnly} notes={o.notes ?? []} selectedNoteId={null} activeSelection={i === 0 ? active() : null} notesOpen={notesOpen()}
        onSelectAnchor={(s: any) => (w.__said.push({ pane: i, ...s }), o.holds && setActive(s))} onNoteSelect={(id: string) => w.__said.push({ note: id })} onSaveStateChange={() => {}} />
    </div>
  )) as any, host);
  w.__close = () => (dispose(), host.remove());
};
/** The whole surface, for the editor. */
const edit = () => {
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;inset:0;display:grid";
  document.body.append(host);
  const dispose = render(() => <DeliverableSurface deliverable={d} revision={rev("rev_1")} fileUrl="/f/columns.pdf" placement="fullpage" theme="light" me={{ kind: "member", member: "mem_1" } as any} notes={[]} sendCommand={(async () => ({})) as any} adapter={pdfAdapter as any} saveSink={{ save: async () => ({ version: "rev_2" }) } as any} confirmDiscard={() => true} compare={null} canCompare={false} onPlacementChange={() => {}} onClose={() => {}} notesOpen={false} authorName={() => "You"} {...({} as any)} />, host);
  w.__close = () => (dispose(), host.remove());
};
w.__t = { read, edit };
`;

/** Before any of the page's own code: the pointers this device has, and who listens on the document and the window. */
const INIT = (fine) => `(() => {
  const mm = window.matchMedia.bind(window);
  window.matchMedia = (q) => (q === "(any-pointer: fine)" ? Object.assign(new EventTarget(), { matches: ${fine}, media: q }) : ${fine ? "mm(q)" : `q === "(pointer: coarse)" ? Object.assign(new EventTarget(), { matches: true, media: q }) : mm(q)`});
  const kept = new Map();
  const id = new WeakMap();
  let n = 0;
  const key = (t, type, f, o) => { if (!id.has(f)) id.set(f, ++n); return [t === window ? "w" : "d", type, id.get(f), !!(typeof o === "object" ? o?.capture : o)].join(":"); };
  for (const t of [window, document]) {
    const add = t.addEventListener, off = t.removeEventListener;
    t.addEventListener = function (type, f, o) {
      if (f && !o?.once && !o?.signal?.aborted) { const k = key(t, type, f, o); kept.set(k, type); o?.signal?.addEventListener("abort", () => kept.delete(k), { once: true }); }
      return add.call(this, type, f, o);
    };
    t.removeEventListener = function (type, f, o) { if (f) kept.delete(key(t, type, f, o)); return off.call(this, type, f, o); };
  }
  window.__listening = () => { const by = {}; for (const type of kept.values()) by[type] = (by[type] ?? 0) + 1; return by; };
})()`;

const HELPERS = `(() => {
  window.__pane = (i = 0) => document.querySelectorAll(".dla-pdf")[i];
  /** The words' own box on screen (a text layer's span may be wider or narrower than its glyphs). */
  window.__at = (words, i = 0) => { const s = [...window.__pane(i).querySelectorAll(".textLayer span")].find((x) => x.textContent.includes(words)); if (!s) return null; const r = document.createRange(), t = s.firstChild, n = t.data.indexOf(words); r.setStart(t, n); r.setEnd(t, n + words.length); const b = r.getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height }; };
  window.__box = (sel, i = 0) => { const r = window.__pane(i).querySelector(sel).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; };
  /** Whether words are drawn chosen by textglide. */
  window.__glide = (i = 0) => !!window.__pane(i)?.querySelector(".dla-glide .textglide-fill path[d]");
  window.__button = (label) => [...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.getAttribute("aria-label") === label || b.textContent.trim() === label));
  window.__marks = (kind) => document.querySelectorAll('.pdfe-objs [data-kind="' + kind + '"]').length;
  // A field of the app's own beside the viewer: a composer, and where a copy is pasted to read it.
  const t = Object.assign(document.createElement("textarea"), { id: "field" });
  t.style.cssText = "position:fixed;left:0;bottom:0;width:400px;height:40px;z-index:99999";
  document.body.append(t);
  // Words of the app's own outside the file: a press there lets the browser's selection go.
  const p = Object.assign(document.createElement("p"), { id: "elsewhere", textContent: "Said in the thread" });
  p.style.cssText = "position:fixed;right:0;bottom:0;width:400px;height:40px;margin:0;z-index:99999;background:#fff";
  document.body.append(p);
  /** The boxes drawn round a place, and the lines tinted for a note's words: in sight, as fractions of the page. */
  window.__boxed = () => document.querySelectorAll(".dla-sel").length;
  window.__tint = () => { const p = window.__box(".dla-pdf-page"); return [...document.querySelectorAll(".dla-words")].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return { l: (r.left - p.x) / p.w, r: (r.right - p.x) / p.w, h: r.height / p.h }; }); };
  return true;
})()`;

async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdf-words-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdf-words-out-"));
  let server;
  let browser;
  const close = async () => {
    await browser?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="paper"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>*,*::before,*::after{box-sizing:border-box}</style></head><body style="margin:0"><script type="module" src="./entry.tsx"></script></body></html>');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: '""' },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", minify: false, rollupOptions: { output: { chunkFileNames: (c) => (Object.keys(c.modules ?? {}).concat(c.moduleIds ?? []).some((m) => /node_modules\/textglide\//.test(m)) ? "assets/textglide-[hash].js" : "assets/[name]-[hash].js") } } },
    });
    const pdfs = { "/f/columns.pdf": Buffer.from(columnsPdf()), "/f/other.pdf": Buffer.from(samplePdf({ field: false })) };
    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      if (pdfs[path]) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": pdfs[path].length }).end(pdfs[path]);
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    browser = await launchBrowser();
  } catch (e) {
    await close();
    throw e;
  }
  return { browser, close, url: `http://127.0.0.1:${server.address().port}/` };
}

const LEFT = ["Harbour traffic rose in spring", "as two new berths opened and", "the night crane crews doubled"];
const RIGHT = /Fuel|carriers|older ships/;

describe(`words chosen on a PDF with a mouse (${BROWSER})`, { skip: !process.env.CHROME && !process.env.PLAYWRIGHT_DIR && "CHROME is not set", timeout: 300_000 }, () => {
  let h;
  let page;
  const errors = [];
  const ready = async (p) => {
    p.on("pageerror", (e) => errors.push(String(e?.stack ?? e)));
    await p.goto(h.url);
    await p.waitForFunction("!!window.__t");
    await p.evaluate(HELPERS);
  };
  before(async () => {
    h = await harness();
    page = await h.browser.newPage({ viewport: { width: 1440, height: 900 } });
    await page.addInitScript(INIT(true));
    await ready(page);
  });
  after(async () => {
    await h?.close();
  });

  const run = (expression) => page.evaluate(expression);
  const until = (expression, p = page) => p.waitForFunction(expression, null, { timeout: 30_000, polling: 50 });
  const rest = (ms = 250) => page.waitForTimeout(ms);
  const said = () => run("window.__said");
  /** Once textglide (where it runs) has the page: `data-textglide-page` is its own mark on it. */
  const taken = (panes = 1) => until(`${FIREFOX} || document.querySelectorAll("[data-textglide-page]").length === ${panes}`);
  const open = async (how, o = {}) => {
    await run(`(window.__close?.(), window.__close = null, getSelection().removeAllRanges(), field.blur(), (field.value = ""), sessionStorage.clear(), window.__t[${J(how)}](${J(o)}), true)`);
    for (let i = 0; i < (o.panes ?? 1); i++) await until(`${pageDrawn(`window.__pane(${i})`)} && !!window.__at("Harbour report", ${i})`);
    await taken(o.panes);
  };
  const drag = async (points, clicks = 1) => {
    await page.mouse.move(points[0].x, points[0].y);
    await page.mouse.down({ clickCount: clicks });
    for (const p of points.slice(1)) await page.mouse.move(p.x, p.y, { steps: 6 });
    await page.mouse.up({ clickCount: clicks });
  };
  /** From the start of `from` to the end of `to`. */
  const across = async (from, to, i = 0) => {
    const a = await run(`window.__at(${J(from)}, ${i})`);
    const b = await run(`window.__at(${J(to)}, ${i})`);
    assert.ok(a && b, `${from} … ${to} on the page`);
    return [{ x: a.x + 1, y: a.y + a.h / 2 }, { x: b.x + b.w - 1, y: b.y + b.h / 2 }];
  };
  const button = async (label) => {
    await until(`!!window.__button(${J(label)}) && !window.__button(${J(label)}).disabled`);
    await run(`(window.__button(${J(label)}).click(), true)`);
  };
  /**
   * What Copy gives, read by pasting it in the app's field. Playwright's WebKit makes no copy of a key pressed off a
   * field, on any page: there the command itself is asked for, as the Edit menu and the context menu ask.
   */
  const copied = async () => {
    if (BROWSER === "webkit") assert.equal(await run(`document.execCommand("copy")`), true);
    else await page.keyboard.press("Control+c");
    await run(`(field.value = "", field.focus(), true)`);
    await page.keyboard.press("Control+v");
    return run("field.value");
  };
  const flat = (s) => s.replace(/\s+/g, " ").trim();

  test("Firefox keeps its own: no textglide, a drag still says its quote", { skip: !FIREFOX && "Firefox alone" }, async () => {
    await open("read", { holds: true, notesOpen: true });
    await rest();
    assert.equal(await run(`!!document.querySelector("[data-textglide-page], .textglide-overlay")`), false);
    await drag(await across(LEFT[0], LEFT[0]));
    await rest();
    const s = await said();
    assert.equal(s.length, 1, J(s));
    assert.match(s[0].text_quote, /arbour traffic rose in sprin/);
    // The browser draws its own choice; once that goes, the note's words are tinted in its place, and never boxed.
    assert.deepEqual([await run("window.__boxed()"), (await run("window.__tint()")).length], [0, 0]);
    await run("(getSelection().removeAllRanges(), true)");
    await until("window.__tint().length === 1");
    assert.equal(await run("window.__boxed()"), 0);
  });

  test("a drag down one column takes that column alone, says one quote, and Copy gives the same words", glides, async () => {
    await open("read");
    await drag(await across(LEFT[0], LEFT[2]));
    await rest();
    const s = await said();
    assert.equal(s.length, 1, J(s));
    assert.equal(flat(s[0].text_quote), LEFT.join(" "));
    assert.doesNotMatch(s[0].text_quote, RIGHT);
    // The box around them is the left column's: from 72pt, over three lines, short of the right one's 330pt.
    const r = s[0].rect;
    assert.ok(r.x > 72 / 612 - 0.02 && r.x + r.w < 320 / 612 && r.h > 40 / 792 && r.h < 70 / 792, J(r));
    assert.equal(await run("window.__glide()"), true);
    // Drawn once: the browser's own choice is the same words, and is not painted under textglide's.
    assert.equal(await run(`getComputedStyle(window.__pane().querySelector(".textLayer span"), "::selection").backgroundColor`), "rgba(0, 0, 0, 0)");
    assert.equal(await run("getSelection().isCollapsed"), false, "the context menu's Copy has words");
    const c = await copied();
    assert.equal(flat(c), LEFT.join(" "));
    // The field took the keys: the words are let go.
    await until("!window.__glide()");
  });

  test("a plain click says nothing and lets the words go; a double click takes a word; so does a press off the page", glides, async () => {
    await open("read");
    const [from] = await across("traffic", "traffic");
    const mid = { x: from.x + 8, y: from.y };
    await page.mouse.click(mid.x, mid.y);
    await rest(600);
    assert.deepEqual(await said(), []);
    await page.mouse.dblclick(mid.x, mid.y);
    await rest();
    assert.deepEqual((await said()).map((s) => s.text_quote), ["traffic"]);
    await rest(500);
    await page.mouse.click(mid.x, mid.y);
    await until("!window.__glide()");
    await rest(500);
    await page.mouse.dblclick(mid.x, mid.y);
    await until("window.__glide()");
    const p = await run(`window.__box(".dla-pdf-page")`);
    // Within the view's own padding: a browser whose scrollbars take no room leaves 20px beside the page.
    assert.ok(p.x > 12, `room beside the page: ${J(p)}`);
    await page.mouse.click(p.x - 10, p.y + 200);
    await until("!window.__glide()");
    assert.equal((await said()).length, 2);
  });

  test("words turned on their side, a ligature, and a word cut at a line's end", glides, async () => {
    await open("read");
    await button("Next page");
    await until(`!!window.__at("Notes on method")`);
    await taken();
    // One in the text, one stamped in the margin: textglide leaves the stamp to the browser, never the nearest line.
    for (const words of ["Turned side", "Filed in May 2026"]) {
      const side = await run(`window.__at(${J(words)})`);
      assert.ok(side.h > side.w && side.y > 0 && side.y + side.h < 840, `it stands on its side, in sight: ${J(side)}`);
      await drag([{ x: side.x + side.w / 2, y: side.y + side.h - 1 }, { x: side.x + side.w / 2, y: side.y + 1 }]);
      await rest(500);
      assert.equal(await run("window.__glide()"), words === "Turned side", words);
    }
    await drag(await across("counted", "berth"));
    await rest(500);
    const line = await run(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes("counted every")); const r = s.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
    await drag([{ x: line.x + 1, y: line.y + line.h / 2 }, { x: line.x + line.w - 1, y: line.y + line.h / 2 }]);
    await rest(500);
    await drag(await across("Each", "night"));
    await rest();
    const s = (await said()).map((x) => flat(x.text_quote));
    assert.equal(s.length, 5, J(s));
    assert.equal(s[0], "Turned side");
    assert.match(s[1], /iled in May 202/);
    assert.equal(s[2], "counted every berth");
    assert.equal(s[3], "The office counted every berth");
    // Kept as the page has it: a real hyphen is never taken for a line's.
    assert.match(s[4], /^Each count was made at mid- ?night$/);
    assert.ok((await said()).every((x) => x.page_index === 1));
  });

  test("words stay chosen through a zoom, for Copy and the context menu; a page turned or another file lets them go", glides, async () => {
    await open("read");
    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    const was = await run(`window.__box(".dla-pdf-page")`);
    for (const label of ["Zoom in", "Zoom out", "Fit width"]) {
      await button(label);
      await rest(700);
      await until("window.__glide()");
    }
    await button("Zoom in");
    await until(`Math.abs(window.__box(".dla-pdf-page").w - ${was.w}) > 20 && window.__glide()`);
    await rest(500);
    // Drawn over the same words at the new size, the browser's own set on them again.
    const over = await run(`(() => { const g = window.__pane().querySelector(".textglide-fill path").getBoundingClientRect(), a = window.__at(${J(LEFT[0])}), b = window.__at(${J(LEFT[1])}); return { top: g.top - a.y, left: g.left - a.x, foot: g.bottom - (b.y + b.h) }; })()`);
    for (const [k, v] of Object.entries(over)) assert.ok(Math.abs(v) < 12, `${k}: ${J(over)}`);
    assert.match(flat(await run("getSelection().toString()")), /^Harbour traffic rose in spring/);
    assert.equal((await said()).length, 1, "a zoom says nothing again");
    assert.equal(flat(await copied()), LEFT.slice(0, 2).join(" "));

    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    await button("Next page");
    await until(`!!window.__at("Notes on method") && !window.__glide()`);
    await button("Previous page");
    await until(`!!window.__at(${J(LEFT[0])})`);
    await taken();
    assert.equal(await run("window.__glide()"), false);
    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    await run(`(window.__setFile("other"), true)`);
    await until(`!!window.__at("SECRET-42")`);
    await taken();
    assert.equal(await run("window.__glide()"), false);
    await drag(await across("Invoice", "due"));
    await rest();
    assert.equal(flat((await said()).at(-1).text_quote), "Invoice 2026 SECRET-42 total due", "the new file's words are chosen the same way");
  });

  test("Select all is this page's alone and says no quote; Escape lets the words go before anything around the view", glides, async () => {
    await open("read");
    await button("Next page");
    await until(`!!window.__at("Notes on method")`);
    await taken();
    await run(`(window.__esc = [], document.addEventListener("keydown", (e) => e.key === "Escape" && window.__esc.push(e.defaultPrevented)), document.querySelector(".dla-pdf-view").focus(), true)`);
    await page.keyboard.press("Control+a");
    await until("window.__glide()");
    await rest();
    assert.deepEqual(await said(), []);
    await page.keyboard.press("Escape");
    await until("!window.__glide()");
    await page.keyboard.press("Escape");
    assert.deepEqual(await run("window.__esc"), [true, false], "the first is the words', the second is left to the view's surroundings");
    await page.keyboard.press("Control+a");
    await until("window.__glide()");
    const all = flat(await copied());
    assert.match(all, /Notes on method/);
    assert.doesNotMatch(all, /Harbour report|Closing page/);
    // A drag let go of by Escape chooses nothing.
    const [a, b] = await across("Each", "mid");
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 6 });
    await until("window.__glide()");
    await page.keyboard.press("Escape");
    await until("!window.__glide()");
    await page.mouse.move(a.x + 20, a.y);
    await page.mouse.up();
    await rest();
    assert.equal(await run("window.__glide()"), false);
    assert.deepEqual(await said(), []);
  });

  test("a field's Copy is its own; the browser's own choice, made after, takes over; a drag past the page still counts", glides, async () => {
    await open("read");
    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    await run(`(field.value = "words of the composer", field.focus(), field.select(), true)`);
    await until("!window.__glide()");
    assert.equal(await copied(), "words of the composer");
    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    await run(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes("Figure 1")); getSelection().selectAllChildren(s); return true; })()`);
    await until("!window.__glide()");
    assert.equal(await run("getSelection().toString()"), "Figure 1. Berths in use", "and stays as it was made");
    const p = await run(`window.__box(".dla-pdf-page")`);
    const [a] = await across(LEFT[1], LEFT[1]);
    const before = (await said()).length;
    await drag([a, { x: a.x + 60, y: a.y }, { x: p.x - 10, y: a.y + 40 }]);
    await rest();
    assert.equal((await said()).length, before + 1, "let go in the view's gutter");
  });

  test("Notes open: off the words a click pins and a drag boxes, on them a drag quotes, a pin opens its note", glides, async () => {
    const note = { id: "nte_1", selector: { kind: "page", page_index: 0, rect: { x: 0.2, y: 0.3, w: 0.1, h: 0.05 } }, body: "", status: "open", number: 1 };
    await open("read", { notesOpen: true, notes: [note] });
    const p = await run(`window.__box(".dla-pdf-page")`);
    const at = (x, y) => ({ x: p.x + p.w * x, y: p.y + p.h * y });
    // In sight at Fit width, under the last line and beside the note.
    await page.mouse.click(at(0.5, 0.3).x, at(0.5, 0.3).y);
    await rest(500);
    await drag([at(0.6, 0.28), at(0.8, 0.34)]);
    await rest(500);
    await drag(await across(LEFT[0], LEFT[0]));
    await rest(500);
    // The context menu's press, then the pin's: the words stay chosen, and are not said again.
    const [w0] = await across("traffic", "traffic");
    await page.mouse.click(w0.x + 8, w0.y, { button: "right" });
    await rest();
    const n = await run(`window.__box(".dla-pin-n")`);
    await page.mouse.click(n.x + n.w / 2, n.y + n.h / 2);
    await rest();
    const s = await said();
    assert.equal(s.length, 4, J(s));
    assert.ok(!s[0].rect && !s[0].text_quote && s[0].page_index === 0, J(s[0]));
    assert.ok(s[1].rect && !s[1].text_quote && Math.abs(s[1].rect.w - 0.2) < 0.02, J(s[1]));
    assert.equal(s[2].text_quote, LEFT[0]);
    assert.deepEqual(s[3], { note: "nte_1" });
  });

  test("a click elsewhere in the app lets the words go; one on the file's own bar, a right-click and a zoom after it keep them", glides, async () => {
    await open("read");
    const choose = async () => {
      await drag(await across(LEFT[0], LEFT[1]));
      await until("window.__glide()");
      await rest(500);
    };
    const kept = async (why) => {
      await rest(500);
      assert.equal(await run("window.__glide()"), true, why);
    };
    // The room between the bar's tools: the bar alone, no button and no field.
    const bar = await run(`(() => { const row = document.querySelector(".dla-tools"), r = row.getBoundingClientRect(); for (let x = r.right - 4; x > r.left; x -= 4) if (document.elementFromPoint(x, r.top + r.height / 2) === row) return { x, y: r.top + r.height / 2 }; return null; })()`);
    assert.ok(bar, "room between the bar's tools");
    // Past its words, where a Mac's right-click would choose one.
    const said = await run(`(() => { const r = document.querySelector("#elsewhere").getBoundingClientRect(); return { x: r.right - 40, y: r.top + r.height / 2 }; })()`);
    await choose();
    await page.mouse.click(bar.x, bar.y);
    await kept("the file's own bar");
    await page.mouse.click(said.x, said.y, { button: "right" });
    await kept("a right-click");
    await button("Zoom in");
    await kept("a zoom");
    await page.mouse.click(said.x, said.y);
    await until("!window.__glide()");
  });

  test("Notes open: words are never boxed, stay blue while their note is written, and go once it is placed", glides, async () => {
    await open("read", { holds: true, notesOpen: true });
    const drawn = async () => ({ glide: await run("window.__glide()"), boxed: await run("window.__boxed()"), lines: (await run("window.__tint()")).length });
    await drag(await across(LEFT[0], LEFT[2]));
    await rest();
    assert.deepEqual(await drawn(), { glide: true, boxed: 0, lines: 0 });
    // Its note is written: the field has the keys and its own Copy, a click elsewhere too, and the blue stays.
    const p = await run(`document.querySelector("#field").getBoundingClientRect().toJSON()`);
    await page.mouse.click(p.x + 100, p.y + p.height / 2);
    await page.keyboard.type("Which berths?");
    await rest();
    assert.equal(await run("field.value"), "Which berths?");
    assert.deepEqual(await drawn(), { glide: true, boxed: 0, lines: 0 }, "while it is written");
    await run("(field.select(), true)");
    assert.equal(await copied(), "Which berths?", "the field's own words, never the page's");
    // Placed (the surface lets its place go): so do the words.
    await run("(window.__setActive(null), true)");
    await until("!window.__glide()");
    assert.deepEqual(await drawn(), { glide: false, boxed: 0, lines: 0 });

    // Let go of on the page with the note still to write: its lines are tinted where they are, in their own column.
    await drag(await across(LEFT[0], LEFT[2]));
    await until("window.__glide()");
    await run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
    await page.keyboard.press("Escape");
    await until("!window.__glide() && window.__tint().length === 3");
    assert.equal(await run("window.__boxed()"), 0);
    for (const r of await run("window.__tint()")) assert.ok(r.l > 66 / 612 && r.r < 320 / 612 && r.h < 24 / 792, J(r));
    // Another page has none of them, and turned back to, they are there still.
    await button("Next page");
    await until(`!!window.__at("Notes on method")`);
    assert.equal((await drawn()).lines, 0);
    await button("Previous page");
    await until(`!!window.__at(${J(LEFT[0])}) && window.__tint().length === 3`);
    // Notes closed: nothing stands in for words let go of.
    await run("(window.__setNotesOpen(false), true)");
    await until("window.__tint().length === 0");
    assert.equal(await run("window.__boxed()"), 0);
  });

  test("read with Notes closed, the words are blue alone, and nothing is drawn once they go", glides, async () => {
    await open("read", { holds: true });
    await drag(await across(LEFT[0], LEFT[2]));
    await until("window.__glide()");
    assert.deepEqual([await run("window.__boxed()"), await run("window.__tint()")], [0, []]);
    await run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
    await page.keyboard.press("Escape");
    await until("!window.__glide()");
    await rest();
    assert.deepEqual([await run("window.__boxed()"), await run("window.__tint()")], [0, []]);
  });

  test("a mouse's press never darkens the ground as the keyboard's focus does, and Tab still does", glides, async () => {
    await open("read");
    const ground = () => run(`getComputedStyle(document.querySelector(".dla-pdf-view")).backgroundColor`);
    const here = () => run(`document.activeElement === document.querySelector(".dla-pdf-view")`);
    const resting = await ground();
    await drag(await across(LEFT[0], LEFT[2]));
    await until("window.__glide()");
    await rest();
    assert.equal(await here(), true, "textglide gives the view the keys");
    assert.equal(await ground(), resting, "after a drag");
    await page.keyboard.press("Control+c");
    await rest();
    assert.equal(await ground(), resting, "nor for a shortcut");
    // From the app's field, as after a note or a message typed: the keyboard was in use until the press.
    await run("(field.focus(), true)");
    await page.keyboard.type("Berth");
    await drag(await across(LEFT[0], LEFT[1]));
    await rest();
    assert.deepEqual([await here(), await ground()], [true, resting], "a drag after typing elsewhere");
    // By Tab, from the row over the page.
    await run(`(document.querySelector(".dla-tools input").focus(), true)`);
    for (let i = 0; i < 25 && !(await here()); i++) await page.keyboard.press("Tab");
    assert.equal(await here(), true, "Tab comes to the view");
    await rest();
    assert.notEqual(await ground(), resting, "focused by Tab");
  });

  test("words the browser chose are tinted once a line, column by column, once they are let go of", async () => {
    // No mouse, so no textglide, in any of the browsers.
    const ctx = await h.browser.newContext({ viewport: { width: 1440, height: 900 } });
    const p = await ctx.newPage();
    try {
      await p.addInitScript(INIT(false));
      await ready(p);
      await p.evaluate("(window.__t.read({ holds: true, notesOpen: true }), true)");
      await until(`${pageDrawn("window.__pane()")} && !!window.__at(${J(LEFT[2])})`, p);
      const [a, b] = await p.evaluate(`[window.__at("Harbour report"), window.__at(${J(LEFT[2])})]`);
      await p.mouse.move(a.x + 2, a.y + a.h / 2);
      await p.mouse.down();
      await p.mouse.move(b.x + b.w - 2, b.y + b.h / 2, { steps: 8 });
      await p.mouse.up();
      await until("window.__said.length === 1", p);
      assert.equal(await p.evaluate(`!!document.querySelector("[data-textglide-page]")`), false);
      await p.evaluate("(getSelection().removeAllRanges(), true)");
      await until("window.__tint().length > 0", p);
      const boxes = await p.evaluate(`[...document.querySelectorAll(".dla-words")].map((e) => { const r = e.getBoundingClientRect(), g = window.__box(".dla-pdf-page"); return { l: (r.left - g.x) / g.w, r: (r.right - g.x) / g.w, t: (r.top - g.y) / g.h, b: (r.bottom - g.y) / g.h }; })`);
      const stacked = boxes.filter((x, i) => boxes.some((y, j) => i !== j && Math.max(0, Math.min(x.r, y.r) - Math.max(x.l, y.l)) * Math.max(0, Math.min(x.b, y.b) - Math.max(x.t, y.t)) > 0.5 * (x.r - x.l) * (x.b - x.t)));
      assert.deepEqual(stacked, [], J(boxes));
      // Every line still has its tint: the middle of each, in its own column, and nothing over the room between the two.
      const at = (words) => p.evaluate(`(() => { const w = window.__at(${J(words)}), g = window.__box(".dla-pdf-page"); return { x: (w.x + w.w / 2 - g.x) / g.w, y: (w.y + w.h / 2 - g.y) / g.h }; })()`);
      for (const words of ["Harbour report", ...LEFT, "Fuel prices", "carriers kept"]) {
        const m = await at(words);
        assert.equal(boxes.filter((x) => x.l < m.x && m.x < x.r && x.t < m.y && m.y < x.b).length, 1, `${words}: ${J(boxes)}`);
      }
      assert.ok(boxes.every((x) => x.r < 325 / 612 || x.l > 325 / 612), J(boxes));
    } finally {
      await ctx.close();
    }
  });

  test("a region keeps its dashed box, and so does Compare's change", async () => {
    await open("read", { holds: true, notesOpen: true });
    const p = await run(`window.__box(".dla-pdf-page")`);
    const at = (x, y) => ({ x: p.x + p.w * x, y: p.y + p.h * y });
    await drag([at(0.6, 0.28), at(0.8, 0.34)]);
    await until("window.__boxed() === 1");
    const box = () => run(`(() => { const p = window.__box(".dla-pdf-page"), b = window.__box(".dla-sel"); return { style: getComputedStyle(document.querySelector(".dla-sel")).borderTopStyle, x: (b.x - p.x) / p.w, w: b.w / p.w }; })()`);
    const region = await box();
    assert.ok(region.style === "dashed" && Math.abs(region.x - 0.6) < 0.02 && Math.abs(region.w - 0.2) < 0.02, J(region));
    assert.deepEqual(await run("window.__tint()"), []);
    await open("read", { panes: 2, placement: "compare", active: { kind: "page", page_index: 0, rect: { x: 0.1, y: 0.15, w: 0.4, h: 0.03 } } });
    await until("window.__boxed() === 1");
    const change = await box();
    assert.ok(change.style === "dashed" && Math.abs(change.x - 0.1) < 0.02 && Math.abs(change.w - 0.4) < 0.02, J(change));
  });

  test("Compare: words chosen on one side let the other's go, and Copy gives the last", glides, async () => {
    await open("read", { panes: 2, placement: "compare" });
    await drag(await across(LEFT[0], LEFT[0], 0));
    await until("window.__glide(0) && !window.__glide(1)");
    await drag(await across(LEFT[2], LEFT[2], 1));
    await until("!window.__glide(0) && window.__glide(1)");
    assert.equal(flat(await copied()), LEFT[2]);
    assert.deepEqual((await said()).map((s) => s.pane), [0, 1]);
  });

  test("Find's marks stand under words chosen, and through them", glides, async () => {
    await open("read");
    await page.fill('.dla-search input[type="search"]', "berths");
    await page.keyboard.press("Enter");
    await until(`document.querySelectorAll(".textLayer .highlight").length === 2`);
    await drag(await across(LEFT[0], LEFT[2]));
    await until("window.__glide()");
    assert.equal(await run(`document.querySelectorAll(".textLayer .highlight").length`), 2);
  });

  test("an inline card keeps the browser's own, and a view moved there and back lets the words go", glides, async () => {
    await open("read");
    await drag(await across(LEFT[0], LEFT[1]));
    await until("window.__glide()");
    await run(`(window.__setPlacement("inline"), true)`);
    await until(`!document.querySelector("[data-textglide-page]") && !window.__glide()`);
    await run(`(window.__setPlacement("fullpage"), true)`);
    await taken();
    assert.equal(await run("window.__glide()"), false);
  });

  test("the editor: each markup tool marks a drag once, line by line; Select raises the bar; the others choose nothing", { ...glides, skip: glides.skip || (!existsSync(resolve(SRC, "deliverables/pdf/wasm/pill_pdf_wasm_bg.wasm")) && "the prebuilt engine is not in the tree") }, async () => {
    await open("edit");
    await button("Edit");
    await until(`!!document.querySelector(".pdfe-bar") && !!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening")`);
    await rest(800);
    await taken();
    /** A mark placed may draw the page again from the edit's own bytes: the next drag waits for it. */
    const still = async () => {
      await rest(600);
      await until(`!document.querySelector(".pdfe-bar[data-busy]") && !!window.__at(${J(LEFT[2])})`);
      await taken();
    };
    const tool = () => run(`document.querySelector(".pdfe-overlay").dataset.tool`);
    const key = async (label, name) => {
      await run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
      await button(label);
      await until(`document.querySelector(".pdfe-overlay").dataset.tool === ${J(name)}`);
    };
    // Select: the bar over the words, once the drag ends; what it marks is their own lines.
    assert.equal(await tool(), "select");
    await drag(await across(LEFT[0], LEFT[1]));
    await until(`!!document.querySelector(".pdfe-markup")`);
    assert.equal(await run(`window.__marks("highlight")`), 0);
    await run(`(document.querySelector('.pdfe-markup [aria-label="Highlight"]').click(), true)`);
    await until(`window.__marks("highlight") === 1 && !document.querySelector(".pdfe-markup") && !window.__glide()`);
    await key("Mark text", "highlight");
    for (const [kind, label, lines] of [["highlight", "Highlight", 3], ["underline", "Underline", 2], ["strike", "Strike through", 2]]) {
      if ((await tool()) !== kind) await key(label, kind);
      await still();
      const was = await run(`window.__marks(${J(kind)})`);
      await drag(await across(LEFT[0], LEFT[lines - 1]));
      await until(`window.__marks(${J(kind)}) === ${was + 1} && !window.__glide()`);
      await rest(500);
      assert.equal(await run(`window.__marks(${J(kind)})`), was + 1, `${kind} once`);
      const drawn = await run(`(() => { const p = window.__box(".dla-pdf-page"); return [...[...document.querySelectorAll('.pdfe-objs [data-kind=${kind}]')].at(-1).querySelectorAll("rect, line")].map((e) => { const r = e.getBoundingClientRect(); return [(r.left - p.x) / p.w * 612, (r.right - p.x) / p.w * 612]; }); })()`);
      assert.equal(drawn.length, lines, `${kind}: a box for each line ${J(drawn)}`);
      for (const [l, r] of drawn) assert.ok(l > 66 && r < 320, `${kind} in its column: ${J(drawn)}`);
      assert.equal(await run(`!!document.querySelector(".pdfe-markup")`), false);
    }
    // Tools that work on the page: a drag over the words chooses none, and taking one up lets the words go.
    await key("Select", "select");
    await still();
    await drag(await across("Fuel", "same"));
    await until(`window.__glide() && !!document.querySelector(".pdfe-markup")`);
    await key("Draw", "ink");
    await until(`!window.__glide() && !document.querySelector(".pdfe-markup")`);
    const ground = () => run(`getComputedStyle(document.querySelector(".dla-pdf-view")).backgroundColor`);
    const resting = await run(`(() => { document.activeElement.blur(); return getComputedStyle(document.querySelector(".dla-pdf-view")).backgroundColor; })()`);
    for (const [label, name] of [[null, "ink"], ["Box", "rect"], ["Redact", "redact"]]) {
      if (label) await key(label, name);
      const was = await run(`window.__marks("highlight") + window.__marks("underline") + window.__marks("strike")`);
      await drag(await across("Harbour report", "Harbour report"));
      await rest(400);
      assert.equal(await run("window.__glide()"), false, name);
      assert.equal(await run("getSelection().isCollapsed"), true, name);
      assert.equal(await ground(), resting, `${name}: the editor's own focus of the view, by a press`);
      assert.equal(await run(`window.__marks("highlight") + window.__marks("underline") + window.__marks("strike")`), was, name);
      // Nor does Select all, with the keys on the page (Shift or not: textglide takes either).
      await run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
      for (const keys of ["Control+a", "Control+Shift+a"]) {
        await page.keyboard.press(keys);
        await rest();
        assert.deepEqual([await run("window.__glide()"), await run("getSelection().isCollapsed")], [false, true], `${name}: ${keys}`);
      }
    }
    // A text box open under its tool has a Select all of its own, and Select has the page's words back.
    await key("Text box", "text");
    const sheet = await run(`window.__box(".dla-pdf-page")`);
    await page.mouse.click(sheet.x + sheet.w * 0.5, sheet.y + sheet.h * 0.3);
    await until(`document.activeElement?.matches(".pdfe-typing")`);
    await page.keyboard.type("Berth 4");
    await page.keyboard.press("Control+a");
    await page.keyboard.type("Berth 5");
    assert.equal(await run(`document.querySelector(".pdfe-typing").value`), "Berth 5");
    await page.keyboard.press("Escape");
    await until(`!document.querySelector(".pdfe-typing")`);
    await key("Select", "select");
    await still();
    await run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
    await page.keyboard.press("Control+a");
    await until("window.__glide()");
  });

  test("nothing is left listening once a view is gone, twenty times over", glides, async () => {
    const cycle = async () => {
      await open("read");
      await drag(await across(LEFT[0], LEFT[0]));
      await run("(window.__close(), window.__close = null, true)");
      await rest(50);
      return run("window.__listening()");
    };
    await cycle();
    const first = await cycle();
    let last;
    for (let i = 0; i < 20; i++) last = await cycle();
    assert.deepEqual(last, first);
  });

  test("a finger's device never loads textglide, and still confirms its words with the bar's button", { skip: FIREFOX && "as Chromium and WebKit" }, async () => {
    const ctx = await h.browser.newContext({ viewport: { width: 834, height: 1194 }, hasTouch: true });
    const p = await ctx.newPage();
    try {
      const asked = [];
      p.on("request", (r) => asked.push(r.url()));
      await p.addInitScript(INIT(false));
      await ready(p);
      await p.evaluate("(window.__t.edit(), true)");
      await until(`${pageDrawn("window.__pane()")} && !!window.__button("Edit")`, p);
      await p.evaluate(`(window.__button("Edit").click(), true)`);
      await until(`!!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening") && !!window.__button("Mark text") && !window.__button("Mark text").disabled`, p);
      await p.waitForTimeout(800);
      await p.evaluate(`(window.__button("Mark text").click(), true)`);
      await until(`document.querySelector(".pdfe-overlay").dataset.tool === "highlight"`, p);
      await p.evaluate(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes(${J(LEFT[0])})); getSelection().selectAllChildren(s); return true; })()`);
      await until(`!!document.querySelector(".pdfe-mark-words")`, p);
      assert.equal(await p.evaluate(`window.__marks("highlight")`), 0, "nothing marked before the finger confirms");
      await p.evaluate(`(document.querySelector(".pdfe-mark-words").click(), true)`);
      await until(`window.__marks("highlight") === 1`, p);
      assert.equal(await p.evaluate(`!!document.querySelector("[data-textglide-page], .textglide-overlay")`), false);
      assert.deepEqual(asked.filter((u) => /textglide/.test(u) && !/\.css/.test(u)), []);
    } finally {
      await ctx.close();
    }
  });

  test("an iPad with a trackpad keeps the browser's own choice of words", { skip: FIREFOX && "as Chromium and WebKit" }, async () => {
    const ctx = await h.browser.newContext({ viewport: { width: 1194, height: 834 }, hasTouch: true, userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15" });
    const p = await ctx.newPage();
    try {
      const asked = [];
      p.on("request", (r) => asked.push(r.url()));
      await p.addInitScript(`Object.defineProperty(Navigator.prototype, "maxTouchPoints", { get: () => 5, configurable: true })`);
      await p.addInitScript(INIT(true));
      await ready(p);
      await p.evaluate(`(window.__t.read({ holds: true }), true)`);
      await until(`${pageDrawn("window.__pane()")} && !!window.__at(${J(LEFT[0])})`, p);
      await p.waitForTimeout(500);
      const w = await p.evaluate(`window.__at(${J(LEFT[0])})`);
      await p.mouse.move(w.x + 1, w.y + w.h / 2);
      await p.mouse.down();
      await p.mouse.move(w.x + w.w - 1, w.y + w.h / 2, { steps: 6 });
      await p.mouse.up();
      await until("window.__said.length === 1", p);
      assert.match(await p.evaluate("window.__said[0].text_quote"), /arbour traffic rose in sprin/);
      assert.equal(await p.evaluate("getSelection().isCollapsed"), false, "the browser's own");
      assert.equal(await p.evaluate(`!!document.querySelector("[data-textglide-page], .textglide-overlay")`), false);
      assert.deepEqual(asked.filter((u) => /textglide/.test(u) && !/\.css/.test(u)), []);
    } finally {
      await ctx.close();
    }
  });

  // A touch laptop has a mouse too, so textglide is loaded: a finger's `mousedown`, sent once its press has ended, must
  // not be cancelled as a mouse's would be. One test for each thing that would then break.
  describe("a touch laptop, a finger's tap", { skip: BROWSER !== "chromium" && "a touch laptop's browser is Chromium" }, () => {
    /** `go` with a page of its own, the viewer read or edited in it and textglide on its page. */
    const laptop = async (how, go) => {
      const ctx = await h.browser.newContext({ viewport: { width: 1440, height: 900 }, hasTouch: true });
      const p = await ctx.newPage();
      try {
        await p.addInitScript(INIT(true));
        await ready(p);
        await p.evaluate(`(window.__t[${J(how)}]({}), true)`);
        await until(`${pageDrawn("window.__pane()")} && !!window.__at(${J(LEFT[0])})`, p);
        if (how === "edit") {
          await until(`!!window.__button("Edit")`, p);
          await p.evaluate(`(window.__button("Edit").click(), true)`);
          await until(`!!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening") && !!window.__button("Text box") && !window.__button("Text box").disabled`, p);
          await p.waitForTimeout(800);
        }
        await until(`document.querySelectorAll("[data-textglide-page]").length === 1`, p);
        await go(p, async (words) => {
          const b = await p.evaluate(`window.__at(${J(words)})`);
          await p.touchscreen.tap(b.x + b.w / 2, b.y + b.h / 2);
          await p.waitForTimeout(500);
        });
      } finally {
        await ctx.close();
      }
    };

    test("takes the keys from a composer", () =>
      laptop("read", async (p, tap) => {
        await p.evaluate("(field.focus(), true)");
        assert.equal(await p.evaluate("document.activeElement?.id"), "field");
        await tap("peak reached");
        assert.notEqual(await p.evaluate("document.activeElement?.id"), "field");
      }));

    test("lets a finger's words go, and the words bar with them", () =>
      laptop("edit", async (p, tap) => {
        // Set as a finger's handles leave it: the browser's own selection, none of textglide's.
        await p.evaluate(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes(${J(LEFT[0])})); getSelection().selectAllChildren(s); return true; })()`);
        await until(`!!document.querySelector(".pdfe-markup")`, p);
        await tap("peak reached");
        assert.deepEqual(await p.evaluate(`({ chosen: getSelection().toString(), bar: !!document.querySelector(".pdfe-markup") })`), { chosen: "", bar: false });
      }));

    test("puts an open text box down, its words placed", () =>
      laptop("edit", async (p) => {
        await p.evaluate(`(window.__button("Text box").click(), true)`);
        await until(`document.querySelector(".pdfe-overlay").dataset.tool === "text"`, p);
        const sheet = await p.evaluate(`window.__box(".dla-pdf-page")`);
        await p.touchscreen.tap(sheet.x + sheet.w * 0.5, sheet.y + sheet.h * 0.28);
        await until(`document.activeElement?.matches(".pdfe-typing")`, p);
        await p.keyboard.type("Berth 4");
        await p.touchscreen.tap(sheet.x + sheet.w * 0.2, sheet.y + sheet.h * 0.32);
        await p.waitForTimeout(1500);
        assert.deepEqual(await p.evaluate(`({ open: !!document.querySelector(".pdfe-typing"), placed: [...document.querySelectorAll(".pdfe-o-text")].map((e) => e.textContent) })`), { open: false, placed: ["Berth 4"] });
      }));
  });

  test("nothing went wrong in the page", () => assert.deepEqual(errors, []));
});
