// Instrument Sans's companion (public/fonts/InstrumentSans-companion.woff2, tools/fonts/instrument-companion.py) in a
// real browser: the 38 signs Instrument Sans has not drawn come from it and from nowhere else, stand beside the figures
// as if they were its own, and are fetched only for a page that has one.
//
// Measured on the glyphs' own ink, each size drawn at about 220 device pixels an em so a hundredth of one is seen, at
// 11, 13, 15 and 28px, 400 to 700, in Dark and in Light. The fonts are declared as the app declares them: index.html's
// own rule, then design/fonts.css. A canvas chart (sidebar-pages/charts.ts) draws again once the companion is in, and
// only then. Last, the app itself: a thread and a View with the signs in them.
//
//   CHROME=… node --test test/instrument-companion-browser.test.mjs
//   PLAYWRIGHT_DIR=… BROWSER=webkit node --test test/instrument-companion-browser.test.mjs     (WebKit: Safari, iOS, iPadOS)
//
// SHOTS_OUT=<folder> keeps pictures: the specimen, before and after, and the app on a desktop, a tablet and a phone.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const OUT = process.env.SHOTS_OUT ? resolve(process.env.SHOTS_OUT) : "";
if (OUT) mkdirSync(OUT, { recursive: true });

const SIGNS = "¹²³⁰⁴⁵⁶⁷⁸⁹⁻¼½¾⅓⅔⅛⅜⅝⅞±µ′″≠≤≥≈₹₩₺₽₴₪฿₫₱₦";
/** The signs a View types where an icon would stand (test/view-signs.test.mjs), and how wide each is in em among words; in code, 0.6 as every character. */
const TYPED = { "←": 0.85, "→": 0.85, "↔": 1.02, "↗": 0.663, "⋮": 1.39, "⋯": 1.39, "▴": 0.895, "▸": 0.588, "▾": 0.895, "◂": 0.588 };
const WORDS = ["84 m²", "12 m³", "10⁻³", "1½", "₹1,250", "± 0.5 µm", "≠ ≤ ≥ ≈"];
const SIZES = [11, 13, 15, 28];
const WEIGHTS = [400, 500, 600, 700];
const MODES = { dark: ["#121311", "#F4F4F1"], light: ["#F4F4F1", "#121311"] };
const COMPANION = "/fonts/InstrumentSans-companion.woff2";
/** The app's arrows, by the typeface they stand in, and what each file is named inside. */
const ARROWS = "←→↔↗";
const ARROW_FILES = { "Instrument Sans": ["/fonts/InstrumentSans-view-signs.woff2", "Pill View Signs"], "JetBrains Mono": ["/fonts/JetBrainsMono-view-signs.woff2", "Pill View Signs Mono"] };

const MAIN_RULE = /<style>(@font-face\{font-family:"Instrument Sans";[^<]+)<\/style>/.exec(readFileSync(join(APP, "index.html"), "utf8"))[1];
const SHEET = readFileSync(join(APP, "src/design/fonts.css"), "utf8");
/**
 * Chrome on Linux moves each letter to a whole pixel (0.09 em at 11px), whatever the font says, unless a page asks for
 * its true widths; on a Mac, a phone or a tablet every page has them. Said where the spacing itself is looked at.
 */
const TRUE_WIDTHS = "text-rendering:geometricPrecision";
const page = (body = "", style = "") => `<!doctype html><html lang="en"><head><meta charset="utf-8"><style>${MAIN_RULE}</style><link rel="stylesheet" href="/fonts.css"><style>body{margin:0;font-family:"Instrument Sans",serif}${style}</style></head><body>${body}</body></html>`;

let server;
let browser;
let bundle;
/** What was asked for, and how the companion is answered: at once, once `gate` settles, or not at all. */
let asked = [];
let gate = null;
let missing = false;
const companions = () => asked.filter((p) => p === COMPANION).length;
const at = (path) => `http://127.0.0.1:${server.address().port}${path}`;

before(async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-companion-"));
  try {
    writeFileSync(join(dir, "entry.ts"), `export { makeCharts } from ${J(join(APP, "src/sidebar-pages/charts.ts"))};\nexport { frameFonts } from ${J(join(APP, "src/views/fonts.ts"))};\n`);
    const { build } = await import("vite");
    const out = await build({ configFile: false, logLevel: "silent", root: APP, build: { write: false, minify: false, target: "es2022", lib: { entry: join(dir, "entry.ts"), formats: ["es"], fileName: "entry" } } });
    bundle = (Array.isArray(out) ? out[0] : out).output.find((o) => o.type === "chunk").code;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  server = createServer(async (req, res) => {
    const path = new URL(req.url, "http://x").pathname;
    asked.push(path);
    const send = (type, body) => void res.writeHead(200, { "content-type": type, "cache-control": "no-store" }).end(body);
    if (path === "/") return send("text/html; charset=utf-8", page());
    if (path === "/bare") return send("text/html; charset=utf-8", "<!doctype html><meta charset=utf-8><body>");
    if (path === "/fonts.css") return send("text/css", SHEET);
    if (path === "/entry.js") return send("text/javascript", bundle);
    if (path === COMPANION && gate) await gate;
    if (/^\/fonts\/[\w-]+\.woff2$/.test(path) && !(path === COMPANION && missing)) return send("font/woff2", readFileSync(join(APP, "public", path)));
    res.writeHead(404).end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  server?.close();
});

/** A page of its own (nothing kept from the one before), closed after. */
async function open(path, fn, options = {}) {
  const ctx = await browser.newContext({ viewport: { width: 900, height: 700 }, ...options });
  try {
    const p = await ctx.newPage();
    asked = [];
    await p.goto(at(path));
    return await fn(p);
  } finally {
    await ctx.close();
  }
}

/** Both faces in, whatever the page has on it so far. */
const ready = (p) => p.evaluate(async () => (await Promise.all([400, 700].map((w) => document.fonts.load(`${w} 20px "Instrument Sans"`, "1₹"))), await document.fonts.ready, true));

// ------------------------------------------------------------------------------------------------- where a sign is from

test("the signs are drawn by the companion, everything beside them by Instrument Sans, and nothing by the system", async () => {
  await open("/", async (p) => {
    await ready(p);
    // Whatever stands behind it in the stack, a sign is as wide: no engine went past the companion for it.
    const wide = (stack) => p.evaluate(([signs, stack]) => [...signs].map((c) => {
      const s = document.createElement("span");
      s.style.cssText = `position:absolute;white-space:pre;font:400 200px ${stack}`;
      s.textContent = c;
      document.body.append(s);
      const w = s.getBoundingClientRect().width;
      s.remove();
      return w;
    }), [SIGNS, stack]);
    const [serif, mono, none] = [await wide('"Instrument Sans",serif'), await wide('"Instrument Sans",monospace'), await wide("monospace")];
    assert.deepEqual(serif, mono);
    assert.notDeepEqual(mono, none, "the companion's own widths, not the fallback's");
    if (BROWSER !== "chromium") return;
    const cdp = await p.context().newCDPSession(p);
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    for (const words of [...WORDS, ...SIGNS]) {
      await p.evaluate((t) => void (document.body.innerHTML = `<p id="t"></p>`, (document.getElementById("t").textContent = t)), words);
      await p.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
      const { root } = await cdp.send("DOM.getDocument");
      const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: "#t" });
      let fonts = [];
      // None at all is a page not laid out yet, never an answer.
      for (let i = 0; i < 40 && !fonts.length; i++) ({ fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId })), fonts.length || (await sleep(50));
      const own = [...words].some((c) => !SIGNS.includes(c));
      assert.deepEqual(fonts.map((f) => [f.familyName, f.isCustomFont]).sort(), [...(own ? [["Instrument Sans", true]] : []), ["Pill Instrument Companion", true]], words);
    }
  });
});

test("a page with none of the signs never asks for the file; the first sign asks once", async () => {
  await open("/", async (p) => {
    // Every other letter Instrument Sans's own file has, and one it has not.
    await p.evaluate(async () => {
      const t = Array.from({ length: 0x17f - 0x20 }, (_, i) => String.fromCodePoint(0x20 + i)).filter((c) => !/[\x7f-\x9f±²³µ¹¼½¾]/.test(c)).join("");
      document.body.innerHTML = [400, 500, 600, 700].map((w) => `<p style="font-weight:${w}"></p>`).join("");
      for (const e of document.querySelectorAll("p")) e.textContent = `${t} – — ‘ ’ “ ” • … ‹ › € ™ ↑ ↓ − 漢`;
      document.body.getBoundingClientRect();
      await document.fonts.ready;
    });
    await sleep(400);
    assert.ok(asked.includes("/fonts/InstrumentSans-latin.woff2"));
    assert.equal(companions(), 0);
    await p.evaluate(async () => (document.querySelector("p").append(" 84 m²"), document.body.getBoundingClientRect(), await document.fonts.ready));
    await p.evaluate(async () => (document.querySelector("p").append(" 1½ ₹1,250"), document.body.getBoundingClientRect(), await document.fonts.ready));
    await sleep(200);
    assert.equal(companions(), 1);
  });
});

test("a View's own rules draw the signs from the companion too, and the signs it types for icons from their own face", async () => {
  await open("/bare", async (p) => {
    const got = await p.evaluate(async ([signs, typed]) => {
      const { frameFonts } = await import("/entry.js");
      const css = await frameFonts();
      document.head.append(Object.assign(document.createElement("style"), { textContent: css }));
      await document.fonts.load('400 20px "Instrument Sans"', "1₹▾");
      await document.fonts.load('400 20px "JetBrains Mono"', "1▾");
      const wide = (stack, of = signs) => [...of].map((c) => {
        const s = document.createElement("span");
        s.style.cssText = `position:absolute;white-space:pre;font:400 200px ${stack}`;
        s.textContent = c;
        document.body.append(s);
        return s.getBoundingClientRect().width;
      });
      return { ranges: css.match(/unicode-range:/g).length, serif: wide('"Instrument Sans",serif'), mono: wide('"Instrument Sans",monospace'), words: wide('"Instrument Sans",serif', typed), code: wide('"JetBrains Mono",monospace', typed) };
    }, [SIGNS, Object.keys(TYPED).join("")]);
    assert.equal(got.ranges, 3, "the companion's, and the typed signs' for words and for code");
    assert.deepEqual(got.serif, got.mono);
    // As wide as tools/fonts/instrument-view-signs.py made them, which no machine's own face is; in code, on the grid.
    Object.entries(TYPED).forEach(([c, em], i) => {
      assert.ok(Math.abs(got.words[i] / 200 - em) < 0.003, `${c} is ${got.words[i] / 200} em wide, not ${em}`);
      assert.ok(Math.abs(got.code[i] / 200 - 0.6) < 0.001, `${c} is ${got.code[i] / 200} em wide in code, not 0.6`);
    });
  });
});

test("the app's arrows are each typeface's own, in words and in code, and asked for only by a page that has one", async () => {
  await open("/", async (p) => {
    const files = Object.values(ARROW_FILES).map(([file]) => file);
    const got = () => asked.filter((path) => files.includes(path)).sort();
    // The arrows the Latin files keep, and the signs the app draws icons for.
    await p.evaluate(async () => {
      document.body.innerHTML = `<p>State ▾ ⋯ ↑ ↓ 84</p><p style='font-family:"JetBrains Mono",monospace'>▸ ⋮ ↑ ↓ 84</p>`;
      document.body.getBoundingClientRect();
      await document.fonts.ready;
    });
    await sleep(300);
    assert.deepEqual(got(), []);
    for (const [family, [file, inside]] of Object.entries(ARROW_FILES)) {
      const wide = await p.evaluate(async ([family, arrows]) => {
        await document.fonts.load(`400 20px "${family}"`, `0${arrows}`);
        document.body.innerHTML = `<p id="t" style='font-family:"${family}",serif'>r4 → r5</p>`;
        return [...`0${arrows}`].flatMap((c) => [400, 700].map((w) => {
          const s = document.createElement("span");
          s.style.cssText = `position:absolute;white-space:pre;font:${w} 200px "${family}",serif`;
          s.textContent = c;
          document.body.append(s);
          const { width } = s.getBoundingClientRect();
          s.remove();
          return width / 200;
        }));
      }, [family, ARROWS]);
      const code = family === "JetBrains Mono";
      [...`0${ARROWS}`].forEach((c, i) => {
        if (code) for (const w of wide.slice(2 * i, 2 * i + 2)) assert.ok(Math.abs(w - 0.6) < 0.001, `${c} is ${w} em wide in code, not 0.6`);
        else if (i) assert.ok(Math.abs(wide[2 * i] - TYPED[c]) < 0.003, `${c} is ${wide[2 * i]} em wide, not ${TYPED[c]}`);
      });
      assert.equal(asked.filter((path) => path === file).length, 1, file);
      if (BROWSER !== "chromium") continue;
      const cdp = await p.context().newCDPSession(p);
      await cdp.send("DOM.enable");
      await cdp.send("CSS.enable");
      const { root } = await cdp.send("DOM.getDocument");
      const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: "#t" });
      let fonts = [];
      for (let i = 0; i < 40 && !fonts.length; i++) ({ fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId })), fonts.length || (await sleep(50));
      assert.deepEqual(fonts.map((f) => [f.familyName, f.isCustomFont]).sort(), [[family, true], [inside, true]]);
    }
  });
});

// ------------------------------------------------------------------------------------------------- how they stand

test("`line-height: normal`: a line with the signs in it is as tall as one without", async () => {
  await open("/", async (p) => {
    await ready(p);
    const taller = await p.evaluate(() => {
      const out = [];
      const e = document.body.appendChild(document.createElement("div"));
      e.style.cssText = "white-space:pre;line-height:normal";
      const tall = (t) => ((e.textContent = t), e.getBoundingClientRect().height);
      for (let size = 10; size <= 40; size += 0.5)
        for (const weight of [400, 500, 600, 700]) {
          e.style.fontSize = `${size}px`;
          e.style.fontWeight = weight;
          const plain = tall("1,250 m 12");
          for (const t of ["₹1,250 m² 1½", "₹", "²", "½", "฿ ₫ ± µ ⁻"]) if (tall(t) !== plain) out.push([size, weight, t, tall(t), plain]);
        }
      return out;
    });
    assert.deepEqual(taller, []);
  });
});

/** Every string, one below another, at one size and weight; `[words, more CSS]`. */
const CELLS = [["₹1"], ["€1"], ["1m²"], ["1m³"], ["mm"], ["1½"], ["1½", "font-variant-numeric:tabular-nums"], ["1²"], ["₫1"], ["=±=≠=≤=≥=≈"]];

/**
 * The ink of each cell of a picture: its runs left to right, each `{ l, r, t, b }` in em (from the picture's edge and the
 * cell's top), edges placed within a pixel by how much of it is covered. Runs in the page, on the page's own picture.
 */
const inkOf = async ([png, cells, rowPx, em, bg, fg]) => {
  const img = new Image();
  img.src = `data:image/png;base64,${png}`;
  await img.decode();
  const c = document.createElement("canvas");
  [c.width, c.height] = [img.naturalWidth, img.naturalHeight];
  const x = c.getContext("2d", { willReadFrequently: true });
  x.drawImage(img, 0, 0);
  const lum = (h) => parseInt(h.slice(3, 5), 16);
  const [from, to] = [lum(bg), lum(fg)];
  return Array.from({ length: cells }, (_, i) => {
    const top = Math.round(i * rowPx);
    const [w, h] = [c.width, Math.round(rowPx)];
    const d = x.getImageData(0, top, w, h).data;
    const ink = (px, py) => Math.min(1, Math.max(0, (d[(py * w + px) * 4 + 1] - from) / (to - from)));
    const col = Array.from({ length: w }, (_, px) => { let m = 0; for (let py = 0; py < h; py++) m = Math.max(m, ink(px, py)); return m; });
    const runs = [];
    for (let px = 0; px < w; px++) {
      if (col[px] < 0.08) continue;
      const l = px;
      while (px + 1 < w && col[px + 1] >= 0.08) px++;
      const row = (py) => { let m = 0; for (let q = l; q <= px; q++) m = Math.max(m, ink(q, py)); return m; };
      let t = 0;
      while (row(t) < 0.08) t++;
      let b = h - 1;
      while (row(b) < 0.08) b--;
      runs.push({ l: (l + 1 - col[l]) / em, r: (px + col[px]) / em, t: (t + 1 - row(t)) / em, b: (b + row(b)) / em });
    }
    return runs;
  });
};

/** `cells` drawn at one size and weight, `scale` device pixels to each of the page's, and the ink of each (`inkOf`). */
async function drawn(p, cells, { size, weight, scale, mode, widths, ems = 9 }) {
  const [bg, fg] = MODES[mode];
  const row = Math.ceil(size * 1.6);
  await p.evaluate(([cells, size, row, weight, bg, fg, widths]) => {
    document.body.style.cssText = `${widths};background:${bg};color:${fg};font-size:${size}px;font-weight:${weight};line-height:${row}px`;
    document.body.innerHTML = "";
    for (const [words, css = ""] of cells) {
      const e = document.body.appendChild(document.createElement("div"));
      e.style.cssText = `padding-left:${size}px;height:${row}px;white-space:pre;${css}`;
      e.textContent = words;
    }
  }, [cells, size, row, weight, bg, fg, widths]);
  const png = (await p.screenshot({ clip: { x: 0, y: 0, width: size * ems, height: row * cells.length } })).toString("base64");
  return p.evaluate(inkOf, [png, cells.length, row * scale, size * scale, bg, fg]);
}
const screenFor = (size, scale, cells) => ({ deviceScaleFactor: scale, viewport: { width: size * 10, height: Math.ceil(size * 1.6) * (cells + 1) } });

describe("beside Instrument Sans's figures", () => {
  for (const size of SIZES)
    test(`${size}px`, async (t) => {
      const scale = Math.round(220 / size);
      await open("/", async (p) => {
        await ready(p);
        const wrong = [];
        const most = {};
        for (const weight of WEIGHTS)
          for (const mode of Object.keys(MODES)) {
            const [rupee, euro, sq, cu, mm, half, tab, sup, dong, maths] = await drawn(p, CELLS, { size, weight, scale, mode, widths: TRUE_WIDTHS });
            const said = `${weight} ${mode}`;
            const hold = (what, value, lo, hi) => {
              const k = `${what}`;
              most[k] = Math.abs(value) > Math.abs(most[k] ?? 0) ? value : (most[k] ?? value);
              if (!(value >= lo && value <= hi)) wrong.push(`${said}: ${what} is ${value.toFixed(4)} em, not ${lo} to ${hi}`);
            };
            const shape = [rupee, euro, sq, cu, mm, sup, dong, maths].map((r) => r.length);
            if (J(shape) !== J([2, 2, 3, 3, 2, 2, 2, 10])) {
              wrong.push(`${said}: signs that touch, or fall apart: ${J(shape)}`);
              continue;
            }
            const gap = (runs, i) => runs[i + 1].l - runs[i].r;
            hold("₹'s top over 1's", rupee[1].t - rupee[0].t, -0.01, 0.01);
            hold("₹'s foot under 1's", rupee[0].b - rupee[1].b, -0.01, 0.01);
            hold("₹1's gap over €1's", gap(rupee, 0) - gap(euro, 0), -0.015, 0.015);
            hold("₫1's gap over €1's", gap(dong, 0) - gap(euro, 0), -0.015, 0.015);
            const middle = (r) => (r.t + r.b) / 2;
            [..."±≠≤≥≈"].forEach((c, i) => hold(`${c}'s middle over ='s`, middle(maths[2 * i]) - middle(maths[2 * i + 1]), -0.02, 0.02));
            hold("m²'s gap", gap(sq, 1), 0.001, gap(mm, 0));
            hold("m³'s gap", gap(cu, 1), 0.001, gap(mm, 0));
            hold("²'s top over 1's", sup[0].t - sup[1].t, -0.02, 0.02);
            hold("³'s top over 1's", cu[0].t - cu[2].t, -0.02, 0.02);
            for (const [what, runs] of [["1½", half], ["1½ (tabular)", tab]]) {
              const rest = runs.slice(1);
              if (!rest.length) {
                wrong.push(`${said}: ${what} touches`);
                continue;
              }
              hold(`${what}'s numerator over 1's top`, runs[0].t - Math.min(...rest.map((r) => r.t)), -0.01, 0.01);
              hold(`${what}'s denominator under 1's foot`, Math.max(...rest.map((r) => r.b)) - runs[0].b, -0.01, 0.01);
              hold(`${what}'s gap`, gap(runs, 0), 0.001, 0.4);
            }
          }
        t.diagnostic(`furthest, in em: ${Object.entries(most).map(([k, v]) => `${k} ${v.toFixed(4)}`).join("; ")}`);
        assert.deepEqual(wrong, []);
      }, screenFor(size, scale, CELLS.length));
    });

  // As the app draws it: the smallest words, the boldest, and whatever whole pixels the engine moves them to.
  // Close, then: whole pixels leave ₦1 0.05px apart in Chrome on Linux (0.38px in WebKit), so 60 pixels are drawn to each.
  // A browser that rounds otherwise could close that with no change to the font, so each run says which browser it was and
  // what the closest are, and €1, Instrument Sans's own, is measured beside them. If a sign touches and €1's gap has moved
  // too, it is the browser; if only the sign's has, give it more room after it. ₦ is in the font script's BEFORE_FIGURES
  // already, which only gives a sign €'s room: more than that is a larger amount where `build` weighs those signs, and
  // the same in `check`, which holds their room to €'s.
  test("11px at 700, the engine's own widths: no sign touches what it stands beside", async (t) => {
    const beside = (c) => ("€₹₩₺₽₴₪฿₫₱₦".includes(c) ? `${c}1` : c === "µ" ? "µm" : "¹²³⁰⁴⁵⁶⁷⁸⁹⁻".includes(c) ? `m${c}` : "±≠≤≥≈".includes(c) ? `x${c}1` : `1${c}`);
    const [size, weight, scale, batch] = [11, 700, 60, 2];
    await open("/", async (p) => {
      await ready(p);
      const touching = [];
      const gaps = [];
      const all = ["€", ...SIGNS];
      for (let i = 0; i < all.length; i += batch) {
        const signs = all.slice(i, i + batch);
        const ink = await drawn(p, signs.flatMap((c) => [[c], [beside(c)]]), { size, weight, scale, mode: "light", widths: "", ems: 4 });
        // Each neighbour is one run of ink: fewer than its own and the sign's is two of them run together.
        signs.forEach((c, k) => {
          const [own, runs, words] = [ink[2 * k].length, ink[2 * k + 1], beside(c)];
          if (runs.length !== own + words.length - 1) return void touching.push(words);
          // Where the sign begins, and where it ends.
          const first = words.indexOf(c);
          for (const i of [first - 1, first + own - 1]) if (runs[i] && runs[i + 1]) gaps.push([(runs[i + 1].l - runs[i].r) * size, words]);
        });
      }
      const px = ([v, words]) => `${words} ${v.toFixed(2)}px`;
      const own = gaps.find(([, words]) => words === "€1");
      const closest = gaps.filter((g) => g !== own).sort((a, b) => a[0] - b[0]).slice(0, 5);
      const said = `${BROWSER} ${browser.version()}: closest ${closest.map(px).join(", ")}; Instrument Sans's own ${own ? px(own) : "€1 touches"}`;
      t.diagnostic(said);
      assert.deepEqual(touching.filter((words) => words !== "€1"), [], said);
    }, screenFor(size, scale, 2 * batch));
  });
});

// ------------------------------------------------------------------------------------------------- a chart on a canvas

/** Charts on a page: `clears` counts each time one is drawn, `picture` is what is on it. */
const CHARTS = `(async () => {
  const { makeCharts } = await import("/entry.js");
  const clear = CanvasRenderingContext2D.prototype.clearRect;
  window.clears = 0;
  CanvasRenderingContext2D.prototype.clearRect = function (...a) { window.clears++; return clear.apply(this, a); };
  const charts = makeCharts();
  window.spec = (a, b) => ({ renderer: "canvas", height: 120, labels: ["Mon", "Tue", "Wed"], series: [{ name: a, values: [3, 5, 9] }, { name: b, values: [2, 4, 1] }] });
  window.draw = (a, b) => {
    const el = document.body.appendChild(document.createElement("div"));
    el.style.width = "480px";
    const chart = charts.line(el, window.spec(a, b));
    return { chart, el, picture: () => el.querySelector("canvas")?.toDataURL() ?? "" };
  };
  await document.fonts.load('500 11px "Instrument Sans"', "Area");
  await document.fonts.load('400 11px "JetBrains Mono"', "Mon");
  return true;
})()`;
/** The companion held back until it is let go. */
const held = () => {
  let let_go;
  gate = new Promise((r) => (let_go = r));
  return () => ((gate = null), let_go());
};
const settled = (p) => p.evaluate(async () => (await new Promise((r) => setTimeout(r, 400)), window.clears));

test("a canvas chart draws once more when the companion is in, and is then as one drawn with it", async () => {
  await open("/", async (p) => {
    await p.evaluate(CHARTS);
    const release = held();
    try {
      await p.evaluate(() => void ((window.a = window.draw("Floor m²", "Cost ₹")), (window.first = window.a.picture())));
      assert.equal(await settled(p), 1, "drawn once, whatever is still to come");
    } finally {
      release();
    }
    await p.waitForFunction(() => document.fonts.check('500 11px "Instrument Sans"', "²₹"));
    assert.equal(await settled(p), 2, "once more, and never again");
    const same = await p.evaluate(() => ((window.b = window.draw("Floor m²", "Cost ₹")), [window.a.picture() === window.b.picture(), window.a.picture() !== window.first]));
    assert.deepEqual(same, [true, true]);
    assert.equal(await settled(p), 3, "one mounted with the face in is drawn once");
    assert.equal(companions(), 1);
  });
});

test("a canvas chart taken away, given other names or refused the file is not drawn again for it", async () => {
  await open("/", async (p) => {
    await p.evaluate(CHARTS);
    const release = held();
    try {
      await p.evaluate(() => (window.draw("Floor m²", "Cost ₹").chart.destroy(), true));
      await p.evaluate(() => (window.draw("Floor m²", "Cost ₹").chart.update(window.spec("Floor", "Cost")), true));
      assert.equal(await settled(p), 3);
    } finally {
      release();
    }
    await p.waitForFunction(() => document.fonts.check('500 11px "Instrument Sans"', "²₹"));
    assert.equal(await settled(p), 3, "neither the one taken away nor the one with no sign left");
  });
  missing = true;
  try {
    await open("/", async (p) => {
      await p.evaluate(CHARTS);
      await p.evaluate(() => void window.draw("Floor m²", "Cost ₹"));
      await sleep(400);
      assert.equal(await settled(p), 1, "no file: the first drawing stands");
      assert.ok(companions() >= 1);
    });
  } finally {
    missing = false;
  }
});

test("a canvas chart whose names have none of the signs asks for nothing", async () => {
  await open("/", async (p) => {
    await p.evaluate(CHARTS);
    await p.evaluate(() => void window.draw("Revenue", "Costs"));
    assert.equal(await settled(p), 1);
    assert.equal(companions(), 0);
  });
});

// ------------------------------------------------------------------------------------------------- pictures

test("the specimen, and before and after", { skip: !OUT && "SHOTS_OUT is not set" }, async () => {
  for (const [mode, [bg, fg]] of Object.entries(MODES)) {
    const quiet = mode === "dark" ? "#9FA197" : "#5C5E56";
    const style = `@font-face{font-family:"Before";src:url(/fonts/InstrumentSans-latin.woff2) format("woff2");font-weight:400 700}
      body{${TRUE_WIDTHS};background:${bg};color:${fg};padding:32px;width:1136px;font-size:13px;line-height:20px}
      h2{font:600 13px/20px "Instrument Sans";color:${quiet};margin:24px 0 8px}h2:first-child{margin-top:0}
      .g{display:grid;grid-template-columns:repeat(4,1fr);gap:4px 24px}.g>div{white-space:nowrap}.q{color:${quiet};font:400 11px/16px "Instrument Sans"}
      .w{white-space:normal!important;line-height:1.5}`;
    const sheet = (lines) => SIZES.map((s) => `<h2>${s}px</h2><div class="g">${WEIGHTS.map((w) => `<div class="q">${w}</div>`).join("")}${lines.map((l) => WEIGHTS.map((w) => `<div style="font-weight:${w};font-size:${s}px;line-height:1.5">${l.replaceAll("  ", s === 28 ? " " : "&emsp;")}</div>`).join("")).join("")}</div>`).join("");
    const specimen = sheet(["84 m²  12 m³  10⁻³", "₹1,250  €1,250", "1½  2¾  ± 0.5 µm"]) + `<h2>All 38, 20px</h2><div class="g">${WEIGHTS.map((w) => `<div class="w" style="font-weight:${w};font-size:20px">${[...SIGNS].join(" ")}</div>`).join("")}</div>`;
    const pair = ["84 m²", "12 m³", "1½", "₹1,250", "€1,250"];
    const beside = `<div class="g" style="grid-template-columns:48px repeat(2,1fr)"><div></div><h2 style="margin:0">Before: the system's face</h2><h2 style="margin:0">After: the companion</h2>${[[13, 500], [15, 400], [28, 400], [28, 600], [40, 500]].map(([s, w]) => `<div class="q" style="align-self:center">${s} · ${w}</div>${['"Before",ui-sans-serif,system-ui,sans-serif', '"Instrument Sans"'].map((f) => `<div style='font:${w} ${s}px/1.6 ${f}'>${pair.slice(s > 28 ? 1 : 0).join(s > 28 ? "&ensp;" : "&emsp;")}</div>`).join("")}`).join("")}</div>`;
    const maths = sheet(["5 ≤ x &lt; 9  x ≥ 4", "a = b ≠ c  ≈ 3 × 2", "1 + 2 ± 0.5 − 3", "₫1,250  €1,250"]);
    for (const [name, body] of [["specimen", specimen], ["maths", maths], ["before-after", beside]])
      await open("/", async (p) => {
        await p.setContent(page(body, style));
        await ready(p);
        await p.evaluate(async () => (await document.fonts.load('400 20px "Before"'), await document.fonts.ready, true));
        await sleep(200);
        await p.screenshot({ path: join(OUT, `${name}-${BROWSER}-${mode}.png`), fullPage: true });
      }, { viewport: { width: 1200, height: 400 }, deviceScaleFactor: 2 });
  }
});

/** The app's own screens. The demo needs its hub (pill/target/release) and `CHROME`, as `npm test` has them. */
test("in the app: a thread and a View with the signs in them", { skip: BROWSER !== "chromium" || !process.env.CHROME ? "Chrome over the demo's hub (CHROME)" : false, timeout: 400_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const { newThread, told } = await import("./deliverables-inline-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal, chrome: ["--font-render-hinting=none"] });
  try {
    const project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
    assert.ok(project, "the demo's Cobalt project");
    const thread = await newThread(app.hub, project, "Flat survey: 84 m², 12 m³, ₹1,250");
    await told(app.hub, thread, "The flat's floor is 84 m² and the slab takes 12 m³. Give each wall 1½ coats at ₹1,250 a visit (€1,250 for the hall), cut to ± 0.5 µm.");
    for (const words of ["The hall goes primer → paint.", "`wall → ceiling`"]) await told(app.hub, thread, words);
    const html = `<main class="u-page"><h2>Flat survey</h2><p>Floor 84 m² · Slab 12 m³ · 1½ coats · ₹1,250 a visit</p><p>5 ≤ x &lt; 9 · y ≠ 3 · a = b ≈ c · ±0.5 · ₫1,250 or €1,250</p>
<table class="u-table"><thead><tr><th>Room</th><th>Floor</th><th>Volume</th><th>Paint</th><th>Visit</th></tr></thead><tbody>
<tr><td>Hall</td><td>84 m²</td><td>12 m³</td><td>1½ coats</td><td>₹1,250</td></tr>
<tr><td>Kitchen</td><td>18 m²</td><td>3 m³</td><td>2¾ coats</td><td>€1,250</td></tr>
<tr><td>Study</td><td>11 m²</td><td>2 m³</td><td>1¼ coats</td><td>₹980</td></tr></tbody></table>
<h2>Cost by visit</h2><div id="c"></div></main><script>pill.charts.line(document.getElementById("c"), { renderer: "canvas", labels: ["Mon", "Tue", "Wed", "Thu"], series: [{ name: "Floor m²", values: [20, 41, 63, 84] }, { name: "Cost ₹", values: [12, 25, 31, 48] }] }); pill.ready();</script>`;
    cmd(app.hub, "sidebar_page.upsert", { project, slug: "flat-survey", title: "Flat survey", icon: "bar-chart", html });
    const go = (screen, p = project) => app.run(`(__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
    const screens = {
      thread: async () => (await go({ kind: "thread", id: thread }), await app.until(`document.querySelector(".scr").innerText.includes("slab takes 12 m³")`, 30_000)),
      view: async () => (await go({ kind: "view", slug: "flat-survey" }), await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 30_000)),
    };
    // What the thread's own words are drawn with, as the app has them.
    await screens.thread();
    await app.run("document.fonts.ready.then(() => true)");
    await app.until(`["Instrument Sans", "JetBrains Mono"].every((family) => document.fonts.check('13px "' + family + '"', "→"))`, 15_000);
    await app.send("DOM.enable");
    await app.send("CSS.enable");
    const faces = async (words, within = "*") => {
      await app.run(`(() => { document.querySelector("[data-companion]")?.removeAttribute("data-companion"); const w = document.createTreeWalker(document.querySelector(".scr"), NodeFilter.SHOW_TEXT); for (let n; (n = w.nextNode()); ) if (n.data.includes(${J(words)}) && n.parentElement.closest(${J(within)}) && n.parentElement.getClientRects().length) { n.parentElement.setAttribute("data-companion", ""); return true; } throw new Error("no words"); })()`);
      const { root } = await app.send("DOM.getDocument");
      const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: "[data-companion]" });
      return (await app.send("CSS.getPlatformFontsForNode", { nodeId })).fonts.map((f) => f.familyName).sort();
    };
    for (const words of ["slab takes 12 m³", "Flat survey: 84 m²"]) assert.deepEqual(await faces(words), ["Instrument Sans", "Pill Instrument Companion"], words);
    assert.deepEqual(await faces("primer → paint"), ["Instrument Sans", "Pill View Signs"]);
    assert.deepEqual(await faces("wall → ceiling", "code"), ["JetBrains Mono", "Pill View Signs Mono"]);
    await screens.view();
    const frame = await app.run(`__pillFrameDoc(document.querySelector(".vw-canvas > iframe")).match(/unicode-range:U\\+B1-B3,/g)?.length ?? 0`);
    assert.equal(frame, 1, "the View has the companion's rule");
    if (!OUT) return;
    for (const when of ["after", "before"]) {
      await app.send("Network.enable");
      await app.send("Network.setCacheDisabled", { cacheDisabled: true });
      await app.send("Network.setBlockedURLs", { urls: when === "before" ? ["*InstrumentSans-companion*"] : [] });
      for (const d of [{ name: "desktop", width: 1440, height: 900 }, { name: "tablet", width: 834, height: 1194, touch: true }, { name: "phone", width: 390, height: 844, touch: true, mobile: true }]) {
        if (when === "before" && d.name !== "desktop") continue;
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: !!d.mobile });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!d.touch, maxTouchPoints: d.touch ? 5 : 1 });
        for (const mode of ["dark", "light"]) {
          await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
          for (const [name, show] of Object.entries(screens)) {
            await app.send("Page.reload", {});
            await sleep(700);
            await app.until("typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.col')", 30_000);
            await show();
            await app.run("document.fonts.ready.then(() => true)");
            await sleep(1200);
            // The message itself, not the end of the turn after it.
            if (name === "thread") await app.run(`(() => { const w = document.createTreeWalker(document.querySelector(".scr"), NodeFilter.SHOW_TEXT); for (let n; (n = w.nextNode()); ) if (n.data.includes("slab takes 12 m³")) n.parentElement.scrollIntoView({ block: "center" }); return true; })()`);
            await sleep(400);
            await app.shot(join(OUT, `app-${when}-${name}-${d.name}-${mode}.png`));
          }
        }
      }
    }
  } finally {
    await app.close();
  }
});
