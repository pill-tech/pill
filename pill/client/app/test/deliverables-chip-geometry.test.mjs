// Every chip in a Deliverable's Notes field is one compact 28px pill, under a mouse and under a finger
// (waves/active #38404; owner's iPadOS report: `Whole file` small and clean, `Region ×` and `1 note` fat 44px blobs).
// In a real headless Chrome, the Deliverable Surface built by Vite under the app's own CSS, with a probe canvas
// (deliverables-chip-probe.mjs, which webkit-qa/chip-geometry.mjs measures in WebKit too):
//
//   - `Whole file` and `Region ×` (Notes' target) paint a 28px face
//     (±1), in `--u-t-small`, on a desktop (1440 by 900, a mouse), an iPad upright and on its side (834 by 1194 and
//     1194 by 834, a finger) and a phone (390 by 844, a finger), in Dark and in Light, and right to left;
//   - `Whole file`'s face, read from a shot, is 28px through its middle with round 14px ends, the same in every engine;
//   - under a finger a chip's × is a 44 by 44 press inside its pill (flush with the chip's inline end, never past its
//     start, a short `Pin` and a long name cut by an ellipsis included); every point of
//     the ×'s 44 square is the ×'s, a PDF's hint wrapped under its chip included;
//   - none meets a field (the note's words), nor (past 4px) another control (the Steer bar and its `1 note` are gone,
//     #38561: what waits is the send tray's);
//   - a press on the × (under a finger, 6px above the chip's face) goes back to `Whole file`;
//   - a PDF's hint wraps under `Region ×` on an iPad, and under a finger the × square ends 2px (or more) above the
//     note's words (the 10px row gap pinned in deliverables.css, for WebKit's textarea reach);
//   - under a finger a note's pin (a PDF's, a picture's: adapters.css `.dla-pin`) is a 44 by 44 press centred on its
//     22px number, and on a small box (a 37px line), its number painted as a mouse's is (22 by 22), on a phone's
//     surface too (`data-placement="mobile"`, never a 44px blob); its number stands on its point or off its box's
//     corner at 50% and at 300% (a two-digit one too), left to right and right to left alike; a tap on a painted
//     number or box is its own note's where notes stand close (two 18px lines, two points 16px apart, the later one
//     resolved); under a mouse it presses only what it paints (the probe's pinsProbe, holdsPinHits).
//
// The probe's own checks with no browser (rewriteMediaForCoarse, the finger's matchMedia, the face reading on drawn
// pills, the touch CSS): deliverables-chip-probe.test.mjs, in CI's browser-free step.
//
//   CHROME=… node --test test/deliverables-chip-geometry.test.mjs
//   CHROME=… CHIP_SHOTS=<folder> node --test test/deliverables-chip-geometry.test.mjs   (and the pictures, 2x PNG)

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { DRAFT, MEASURE, PIN_HITS, SETTLED, faceProfile, faceShot, holdsPinHits, holds, holdsFace, near, pinsProbe, serveProbe, WORDS } from "./deliverables-chip-probe.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.CHIP_SHOTS ? resolve(process.env.CHIP_SHOTS) : null;

/** A finger's Chrome: `pointer: coarse` and no hover, as a tablet or a phone reports them. */
const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

/** A Chrome of the test's own (`CHROME`), driven over its DevTools socket; killed if its socket never opens. */
async function openChrome(url, flags = []) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,1200", ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const gone = async () => {
    proc.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  let ws;
  try {
    const wsUrl = await new Promise((res, rej) => {
      let text = "";
      const t = setTimeout(() => rej(new Error(`no DevTools socket in 30s: ${text.slice(-400)}`)), 30_000);
      proc.stderr.on("data", (d) => {
        text += d;
        const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
        if (m) (clearTimeout(t), res(m[1]));
      });
      proc.on("exit", (c) => (clearTimeout(t), rej(new Error(`the browser stopped (${c})`))));
    });
    ws = new WebSocket(wsUrl);
    await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = () => j(new Error("the DevTools socket failed")))));
  } catch (e) {
    await gone();
    throw e;
  }
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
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
  // Once the socket is open, a page that cannot be made or reached stops this Chrome too, never left running.
  let sessionId;
  try {
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
    await send("Runtime.enable", {}, sessionId);
    await send("Page.enable", {}, sessionId);
    await send("Page.navigate", { url }, sessionId);
  } catch (e) {
    try {
      ws.close();
    } catch {}
    await gone();
    throw e;
  }
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await sleep(50);
    }
  };
  const emulate = (d) => send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: !!d.mobile }, sessionId);
  /** A real press (a mouse's, or a finger's tap) at a point of the page. */
  const press = async (x, y) => {
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  /** A box of the page (CSS px), shot at the page's own scale. */
  const shotOf = async (b) => {
    const g = await send("Page.captureScreenshot", { format: "png", clip: { x: b.l, y: b.t, width: b.w, height: b.h, scale: 1 } }, sessionId);
    return Buffer.from(g.data, "base64");
  };
  const close = async () => {
    ws.close();
    await sleep(200);
    await gone();
  };
  return { run, until, emulate, press, shot, shotOf, close, said };
}

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, mobile: false, placement: "fullpage" },
  { name: "tablet", width: 834, height: 1194, coarse: true, mobile: false, placement: "fullpage" },
  { name: "tablet-landscape", width: 1194, height: 834, coarse: true, mobile: false, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, coarse: true, mobile: true, placement: "mobile" },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark", dir: "ltr" },
  { name: "light", mode: "paper", theme: "light", dir: "ltr" },
  { name: "rtl", mode: "ink", theme: "dark", dir: "rtl" },
];

const ready = !!process.env.CHROME;


describe("#38404: one compact 28px chip, a mouse's and a finger's, in Chrome", { skip: !ready && "CHROME is not set" }, () => {
  let served;
  const pages = new Map();
  before(async () => {
    served = await serveProbe();
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  });
  after(async () => {
    for (const p of pages.values()) await p.close();
    await served?.close();
  });
  const pageFor = async (coarse) => {
    if (!pages.has(coarse)) {
      const p = await openChrome(served.url, coarse ? COARSE_FLAGS : []);
      try {
        await p.until("window.__ready === true", 30_000);
      } catch (e) {
        // Not stored in `pages` yet, so `after` would never close it: a Chrome left running.
        await p.close().catch(() => {});
        throw e;
      }
      pages.set(coarse, p);
    }
    return pages.get(coarse);
  };

  for (const d of DEVICES) {
    test(`${d.name} (${d.width}×${d.height}, ${d.coarse ? "a finger" : "a mouse"}): Whole file, Region × and Pin × are one 28px pill`, { timeout: 300_000 }, async () => {
      const page = await pageFor(d.coarse);
      // A device's own: what an earlier device's page threw is not this one's.
      page.said.length = 0;
      await page.emulate(d);
      for (const m of MODES) {
        await page.run(`(document.documentElement.dataset.mode = ${J(m.mode)}, document.documentElement.dir = ${J(m.dir)}, true)`);
        const mount = (o) => page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J({ placement: d.placement, theme: m.theme, notes: [DRAFT], ...o })}), true)`);
        const ctx = (state) => `${d.name} ${m.name} ${state}`;
        const measure = async (state) => {
          await sleep(250);
          await page.until(SETTLED, 5_000);
          const got = await page.run(MEASURE);
          console.log(`  ${ctx(state)}: ${J(got)}`);
          assert.equal(got.coarse, d.coarse, ctx(state) + ": the pointer");
          holds(got, ctx(state));
          return got;
        };
        const snap = async (state) => {
          if (SHOTS && m.name !== "rtl") await page.shot(join(SHOTS, `${state}-${d.name}-${m.name}.png`));
        };
        const targetText = `document.querySelector(".dlv-compose-at .dlv-target .dlv-chip-text")?.textContent.trim()`;

        // Notes open, nothing picked: Whole file in the field.
        await mount({ notesOpen: true });
        await page.until(`!!document.querySelector(".dlv-compose-at .dlv-target")`);
        const whole = await measure("whole");
        const target = whole.chips.find((c) => c.where === "notes");
        assert.equal(target?.text, "Whole file", ctx("whole") + ": the field's target");
        assert.equal(target.x, null, ctx("whole") + ": Whole file has no ×");
        // Whole file's face as painted: 28px through its middle, its ends round.
        const fs = faceShot(target);
        const face = faceProfile(await page.shotOf(fs.clip), fs.at);
        console.log(`  ${ctx("whole")} Whole file's face: ${J(face)}`);
        holdsFace(face, ctx("whole") + " Whole file");
        await snap("whole");

        // A region picked: Region × in the field, beside the same Whole file's size.
        await page.run(`(document.querySelector(".t-region").click(), true)`);
        await page.until(`${targetText} === ${J(WORDS.region)}`);
        const region = await measure("region");
        const rt = region.chips.find((c) => c.where === "notes");
        assert.ok(rt?.x, ctx("region") + ": Region has its ×");
        assert.ok(near(rt.faceH, target.faceH, 0.5), ctx("region") + `: Region × is Whole file's height (${rt.faceH} vs ${target.faceH})`);
        if (d.coarse) {
          // The ×'s square ends 2px (half a pixel's give) above the note's words: WebKit takes a press up to 2px above
          // a textarea as the textarea's, so the × keeps its own.
          assert.ok(region.field?.words, ctx("region") + `: the note's words under the chip: ${J(region.field)}`);
          const clear = region.field.words.t - rt.x.b;
          assert.ok(clear >= 1.5, ctx("region") + `: the ×'s square ends ${clear.toFixed(2)}px above the note's words, not 2: × ${J(rt.x)}, words ${J(region.field.words)}`);
        }
        await snap("region");

        // A pin (a point, no name): `Pin (x, y)` keeps its × inside the chip.
        await page.run(`(document.querySelector(".t-pin").click(), true)`);
        await page.until(`${targetText} === ${J(WORDS.pin)}`);
        await measure("pin");

        // The ×, pressed for real (under a finger, 6px above the chip's face, where only its 44 square reaches).
        const at = await page.run(`(() => { const el = document.querySelector(".dlv-compose-at .dlv-target > .dlv-chip-x"); const x = el.getBoundingClientRect(); const c = el.closest(".dlv-chip").getBoundingClientRect(); return { x: x.left + x.width / 2, y: ${d.coarse} ? c.top - 6 : x.top + x.height / 2 }; })()`);
        await page.press(at.x, at.y);
        await page.until(`${targetText} === "Whole file"`, 5_000);

        // A PDF (its hint long, wrapped under the chip) with a long-named region: the name ends in an ellipsis under
        // the ×'s reach, and the hint starts below the ×'s square, never over its foot (review #38775 P2-1, M3).
        await mount({ notesOpen: true, kind: "pdf" });
        await page.until(`!!document.querySelector(".t-long") && !!document.querySelector(".dlv-compose-at .dlv-compose-hint")`);
        await page.run(`(document.querySelector(".t-long").click(), true)`);
        await page.until(`${targetText}?.startsWith("Storefront")`);
        const long = await measure("pdf-long");
        const lt = long.chips.find((c) => c.where === "notes");
        assert.equal(lt?.text, WORDS.long, ctx("pdf-long") + ": the long name");
        assert.ok(long.hint?.wrapped, ctx("pdf-long") + `: the PDF's hint wraps under the chip: ${J(long.hint)}`);
        if (d.coarse) assert.ok(long.hint.box.t >= lt.x.b - 0.5, ctx("pdf-long") + `: the hint starts below the ×'s square: hint ${J(long.hint.box)}, × ${J(lt.x)}`);
        // The iPad's Notes column (320px) is narrower than the name: cut, its ellipsis under the ×'s reach.
        if (d.name.startsWith("tablet")) assert.equal(lt.cut, true, ctx("pdf-long") + ": the name is cut, its ellipsis under the ×'s reach");
        await page.run(`(document.querySelector(".t-region").click(), true)`);
        await page.until(`${targetText} === ${J(WORDS.region)}`);
        const regPdf = await measure("pdf-region");
        // Region × with a PDF's hint: on the iPad's 320px Notes column the hint wraps under the chip (P2-1), its words
        // below the ×'s square (holds: never meets it).
        if (d.name.startsWith("tablet")) assert.ok(regPdf.hint?.wrapped, ctx("pdf-region") + `: the PDF's hint wraps under Region ×: ${J(regPdf.hint)}`);
        await snap("pdf-region");

      }
      await page.run(`(window.__m?.dispose(), window.__m = null, document.documentElement.dir = "ltr", true)`);
      assert.deepEqual(page.said, [], "the page threw nothing");
    });
  }

  for (const [dir, placement] of [["ltr", null], ["rtl", null], ["ltr", "mobile"], ["rtl", "mobile"]]) {
    test(`a note's pin (${dir}${placement ? `, ${placement}` : ""}): a 44 by 44 press under a finger, a close neighbour never taking its tap, its number painted as a mouse's`, { timeout: 120_000 }, async () => {
      const pins = {};
      for (const d of [DEVICES[0], DEVICES[1]]) {
        const page = await pageFor(d.coarse);
        page.said.length = 0;
        await page.emulate(d);
        await page.run(`(document.documentElement.dataset.mode = "ink", document.documentElement.dir = ${J(dir)}, true)`);
        await page.run(pinsProbe(placement));
        await page.until(`!!document.querySelector(".t-pins .t-zpoint")`);
        await sleep(100);
        const got = await page.run(PIN_HITS);
        console.log(`  ${d.name} ${dir} ${placement ?? ""} pins: ${J(got)}`);
        assert.equal(got.coarse, d.coarse, `${d.name}: the pointer`);
        assert.equal(got.placement, placement, `${d.name}: the surface's placement`);
        holdsPinHits(got, `${d.name} ${dir} ${placement ?? ""}`);
        pins[d.name] = got.pins;
        await page.run(`(document.querySelector(".t-pins")?.remove(), document.documentElement.dir = "ltr", true)`);
        assert.deepEqual(page.said, [], `${d.name}: the page threw nothing`);
      }
      // Zero visual inflation: a finger's number is the mouse's box, across and down (never a 44px blob).
      for (const [name, fine] of Object.entries(pins.desktop)) {
        const coarse = pins.tablet[name].badge;
        assert.ok(near(coarse.w, fine.badge.w, 1) && near(coarse.h, fine.badge.h, 1) && coarse.h <= 23, `${name}: a finger's number ${J(coarse)} is a mouse's ${J(fine.badge)}`);
      }
    });
  }
});
