// [PDF · Acrobat parity, Iter 3A] In a real headless Chrome, on the Deliverable Surface built by Vite as the app builds
// it, with the prebuilt `pill-pdf-wasm` for editing. Checked by behaviour:
//
//   - Fill form: every field is its document's own box (never a finger's 44px floor); under a finger a field too short
//     for 16px words opens the foot's sheet in the tap (focused, 16px, Prev and Next in reading order, Done), a tall
//     field is typed in place, and a 10pt checkbox or radio is tapped from 44px around it while it keeps its own box;
//   - a value the engine refuses: kept in its field and named in the bar's line, Revert giving the saved one back (from the
//     line, or from the sheet under a finger), Dismiss putting away only the notice it was pressed on;
//   - Ink: each stroke a smooth path (no polyline), Solid or Marker (40%), the chosen stroke restyled between them;
//   - Redact: Preview draws the staged areas solid black and back; pointed at, an area blacks out;
//   - the Thumbnails rail: a PDF with bookmarks gets Pages | Outline, an entry goes to its page and the chapter being
//     read is marked; a PDF with none draws no switch;
//   - with `PDF_SHOTS_DIR`: Desktop 1440x900, iPad landscape 1180x820 and portrait 834x1194 (finger) and Phone 390x844
//     (finger) x Dark and Light pictures of the form (and its sheet under a finger), Marker ink, Redact's Preview and the
//     rail's Outline.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { reportPdf } from "./pdf-fixture.mjs";
import { formPdf as signUpPdf } from "./pdf-fixtures.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const HAVE_ENGINE = existsSync(resolve(SRC, "deliverables/pdf/wasm/pill_pdf_wasm_bg.wasm"));

/**
 * An application form of three pages, written by hand as a form-filling app writes one: on page 1 two 12pt text fields
 * (a name and a city), a tall multi-line field, a 10pt checkbox and a two-button radio group (each with its on and off
 * appearances); pages 2 and 3 a chapter each; and bookmarks (Application, with Terms under it, Pricing, Appendix).
 * `most`: the text fields take that many characters, and the city is a password. `held`: what the name and the notes hold.
 */
function formPdf({ most = 0, held = "" } = {}) {
  const limit = most ? `/MaxLen ${most}` : "";
  const value = held && `/V(${held})`;
  const page = (words) => `BT /F1 20 Tf 72 740 Td (${words}) Tj ET BT /F1 11 Tf 72 716 Td (Name) Tj ET BT /F1 11 Tf 72 696 Td (City) Tj ET`;
  const c1 = `${page("Application form")} BT /F1 11 Tf 90 521 Td (I agree to the terms) Tj ET BT /F1 11 Tf 90 501 Td (Basic) Tj ET BT /F1 11 Tf 168 501 Td (Premium) Tj ET`;
  const c2 = "BT /F1 20 Tf 72 740 Td (Chapter 2: Pricing) Tj ET BT /F1 12 Tf 72 700 Td (Basic 40 a month, Premium 90 a month.) Tj ET";
  const c3 = "BT /F1 20 Tf 72 740 Td (Appendix) Tj ET BT /F1 12 Tf 72 700 Td (Terms of service in full.) Tj ET";
  const on = "0 0 0 rg 2 2 6 6 re f";
  const stream = (s, extra = "") => `<<${extra}/Length ${s.length}>>stream\n${s}\nendstream`;
  const ap = (onName) => `/AP<</N<</${onName} 10 0 R/Off 11 0 R>>>>/AS/Off`;
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R/Outlines 19 0 R/PageMode/UseOutlines/AcroForm<</Fields[6 0 R 7 0 R 8 0 R 9 0 R 12 0 R]/DA(/Helv 10 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R 15 0 R 17 0 R]/Count 3>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[6 0 R 7 0 R 8 0 R 9 0 R 13 0 R 14 0 R]>>",
    /* 5 */ stream(c1),
    /* 6 */ `<</Type/Annot/Subtype/Widget/FT/Tx${limit}${value}/T(applicant.name)/Rect[120 712 360 724]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>`,
    /* 7 */ `<</Type/Annot/Subtype/Widget/FT/Tx${limit && `${limit}/Ff 8192`}/T(applicant.city)/Rect[120 692 360 704]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>`,
    /* 8 */ `<</Type/Annot/Subtype/Widget/FT/Tx/Ff 4096${limit}${value}/T(notes)/Rect[72 560 540 660]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>`,
    /* 9 */ `<</Type/Annot/Subtype/Widget/FT/Btn/T(agree)/V/Off/Rect[72 518 82 528]/P 4 0 R/F 4${ap("Yes")}>>`,
    /* 10 */ stream(on, "/Type/XObject/Subtype/Form/BBox[0 0 10 10]"),
    /* 11 */ stream("", "/Type/XObject/Subtype/Form/BBox[0 0 10 10]"),
    /* 12 */ "<</FT/Btn/Ff 49152/T(plan)/V/Off/Kids[13 0 R 14 0 R]>>",
    /* 13 */ `<</Type/Annot/Subtype/Widget/Parent 12 0 R/Rect[72 498 82 508]/P 4 0 R/F 4${ap("Basic")}>>`,
    /* 14 */ `<</Type/Annot/Subtype/Widget/Parent 12 0 R/Rect[150 498 160 508]/P 4 0 R/F 4${ap("Premium")}>>`,
    /* 15 */ "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 16 0 R>>",
    /* 16 */ stream(c2),
    /* 17 */ "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 18 0 R>>",
    /* 18 */ stream(c3),
    /* 19 */ "<</Type/Outlines/First 20 0 R/Last 23 0 R/Count 4>>",
    /* 20 */ "<</Title(Application)/Parent 19 0 R/Next 22 0 R/First 21 0 R/Last 21 0 R/Count 1/Dest[4 0 R/XYZ 0 792 0]>>",
    /* 21 */ "<</Title(Terms)/Parent 20 0 R/Dest[4 0 R/XYZ 0 530 0]>>",
    /* 22 */ "<</Title(Chapter 2: Pricing)/Parent 19 0 R/Prev 20 0 R/Next 23 0 R/Dest[15 0 R/Fit]>>",
    /* 23 */ "<</Title(Appendix)/Parent 19 0 R/Prev 22 0 R/Dest[17 0 R/Fit]>>",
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

/**
 * A tax form's first lines, as a W-9 is laid out: a 12pt business name, a row of 8pt classification boxes 4pt under it
 * (filed after it), a state chosen from a list, and a 12pt date at the page's foot.
 */
function w9Pdf() {
  const text = "BT /F1 18 Tf 72 740 Td (Request for taxpayer details) Tj ET BT /F1 9 Tf 84 689 Td (Individual) Tj ET BT /F1 9 Tf 162 689 Td (C corporation) Tj ET BT /F1 9 Tf 240 689 Td (LLC) Tj ET BT /F1 9 Tf 72 615 Td (State) Tj ET BT /F1 9 Tf 400 75 Td (Date) Tj ET";
  const stream = (s, extra = "") => `<<${extra}/Length ${s.length}>>stream\n${s}\nendstream`;
  const ap = "/AP<</N<</Yes 6 0 R/Off 7 0 R>>>>/AS/Off/V/Off";
  const box = (name, x) => `<</Type/Annot/Subtype/Widget/FT/Btn/T(${name})/Rect[${x} 688 ${x + 8} 696]/P 4 0 R/F 4${ap}>>`;
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]/DA(/Helv 10 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]>>",
    /* 5 */ stream(text),
    /* 6 */ stream("0 0 0 rg 1.5 1.5 5 5 re f", "/Type/XObject/Subtype/Form/BBox[0 0 8 8]"),
    /* 7 */ stream("", "/Type/XObject/Subtype/Form/BBox[0 0 8 8]"),
    /* 8 */ "<</Type/Annot/Subtype/Widget/FT/Tx/T(business)/Rect[72 700 400 712]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
    /* 9 */ box("individual", 72),
    /* 10 */ box("ccorp", 150),
    /* 11 */ box("llc", 228),
    /* 12 */ "<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/T(state)/Opt[(CA)(NY)(TX)]/V()/Rect[100 600 228 612]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
    /* 13 */ "<</Type/Annot/Subtype/Widget/FT/Tx/T(date)/Rect[430 60 540 72]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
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
  "/f/form.pdf": formPdf(),
  "/f/limits.pdf": formPdf({ most: 8 }),
  "/f/over.pdf": formPdf({ most: 8, held: "ABCDEFGHIJKL" }),
  // Its second text field a name too, of another party (as many letters, so the file's offsets hold).
  "/f/parties.pdf": Buffer.from(Buffer.from(formPdf()).toString("latin1").replace("(applicant.city)", "(recipient.name)"), "latin1"),
  "/f/w9.pdf": w9Pdf(),
  // One field in two boxes of the page.
  "/f/twice.pdf": Buffer.from(signUpPdf({ twice: true })),
  "/f/report.pdf": new Uint8Array(reportPdf({ pages: 5, pad: 64, title: "Quarterly report" })),
};

/** A mouse's Chrome: `pointer: fine` and `hover: hover`, as a desktop reports them. */
const FINE_FLAGS = ["--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4"];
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
  let onDrag = null;
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Input.dragIntercepted") onDrag?.(m.params.data);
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
  /** Two quick presses in one place. */
  const doubleClick = async (p) => {
    await mouse("mouseMoved", p.x, p.y, { button: "none" });
    for (const clickCount of [1, 2]) for (const [type, buttons] of [["mousePressed", 1], ["mouseReleased", 0]]) await mouse(type, p.x, p.y, { buttons, clickCount });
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
  /** An editing command as its shortcut gives it ("copy", "paste", "undo"). */
  const command = (name) => send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Unidentified", commands: [name] }, sessionId);
  /** `text` pasted from the clipboard where the caret is. */
  const paste = async (text) => {
    await run(`(document.addEventListener("copy", (e) => (e.preventDefault(), e.clipboardData.setData("text/plain", ${J(text)})), { once: true, capture: true }), true)`);
    await command("copy");
    await command("paste");
  };
  /** `text` by an input method: composed letter by letter, then settled. */
  const compose = async (text) => {
    for (let i = 1; i <= text.length; i++) await send("Input.imeSetComposition", { text: text.slice(0, i), selectionStart: i, selectionEnd: i }, sessionId);
    await type(text);
  };
  /** `text` being composed by an input method, not settled. */
  const composing = (text) => send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length }, sessionId);
  /** An input method's words taken back before they are settled. */
  const composeAndCancel = async (text) => {
    for (const t of [text, ""]) await composing(t);
  };
  /** `text` dragged in from another app and dropped at `p`. */
  const drop = async (text, p) => {
    const data = { items: [{ mimeType: "text/plain", data: text }], dragOperationsMask: 1 };
    for (const type of ["dragEnter", "dragOver", "drop"]) await send("Input.dispatchDragEvent", { type, x: p.x, y: p.y, data }, sessionId);
  };
  /** What is selected dragged by the mouse from `from` and dropped at `to`, as the browser's own drag does it. */
  const dragWords = async (from, to) => {
    await send("Input.setInterceptDrags", { enabled: true }, sessionId);
    try {
      const taken = new Promise((res) => (onDrag = res));
      await press(from);
      for (let i = 1; i <= 4; i++) await moveTo({ x: from.x + ((to.x - from.x) * i) / 4, y: from.y + ((to.y - from.y) * i) / 4 });
      const data = await Promise.race([taken, new Promise((_, rej) => setTimeout(() => rej(new Error("no drag began")), 10_000).unref())]);
      for (const type of ["dragEnter", "dragOver", "drop"]) await send("Input.dispatchDragEvent", { type, x: to.x, y: to.y, data }, sessionId);
      await release(to);
    } finally {
      onDrag = null;
      await send("Input.setInterceptDrags", { enabled: false }, sessionId);
    }
  };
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
  /** A finger's drag through `points` (touch events, as a phone sends them; touch emulation on). */
  const touchDrag = async (points) => {
    const [first, ...rest] = points;
    await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: first.x, y: first.y }] }, sessionId);
    for (const p of rest) {
      await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: p.x, y: p.y }] }, sessionId);
      await new Promise((r) => setTimeout(r, 16));
    }
    await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }, sessionId);
  };
  /** The mouse moved with no button held: what it is over is pointed at (hover). */
  const hover = (p) => mouse("mouseMoved", p.x, p.y, { button: "none" });
  return { run, until, drag, click, doubleClick, press, moveTo, release, hover, touchDrag, key, type, command, paste, compose, composing, composeAndCancel, drop, dragWords, shot, size, close, said, requests };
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
  const srcDir = mkdtempSync(join(here, ".pdfe-iter3a-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdfe-iter3a-out-"));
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
  // And at rest: a press aimed at a sheet's button while the sheet still rises lands below it once it has risen.
  await page.until(`(() => { const e = document.querySelector(${J(sel)}); return !document.getAnimations().some((a) => a.playState === "running" && a.effect?.target?.contains(e)); })()`);
  const b = await page.run(`window.__box(${J(sel)})`);
  assert.ok(b, `${sel} is drawn`);
  return { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) };
};
/** Edit on, then a tool group (and one of its tools) chosen from the bar. */
async function chooseTool(page, group, tool) {
  await page.run(`window.__btn(${J(group)}).click()`);
  if (tool) await page.until(`!!window.__btn(${J(tool)})`).then(() => page.run(`window.__btn(${J(tool)}).click()`));
}
/** A point on the page shown, as fractions of its width and height. */
async function pagePoint(page, fx, fy) {
  const b = await page.run(`window.__box(".dla-pdf-page")`);
  return { x: Math.round(b.x + b.w * fx), y: Math.round(b.y + b.h * fy) };
}
/** Each field drawn for the form tool, with the page's scale (CSS px a point), against the document's own boxes. */
const FIELD_GEO = `(() => {
  const o = document.querySelector(".pdfe-overlay").getBoundingClientRect();
  const k = o.width / 612;
  const f = (n) => {
    const e = document.querySelector('.pdfe-overlay [data-field="' + n + '"]');
    if (!e) return null;
    const r = e.getBoundingClientRect();
    const input = e.matches(".pdfe-check") ? e.querySelector("input").getBoundingClientRect() : r;
    return { tag: e.tagName, tap: e.classList.contains("pdfe-field-tap"), x: r.left - o.left, y: r.top - o.top, w: r.width, h: r.height, iw: input.width, ih: input.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
  };
  return { k, name: f("applicant.name"), city: f("applicant.city"), notes: f("notes"), agree: f("agree") };
})()`;
/** What the engine says of words with "東" in them, and how a field and the bar's notice stand after it. */
const REFUSED = "A form field can't hold “東”.";
const NOTICE = `(document.querySelector(".pdfe-said-t")?.textContent ?? null)`;
/** A field's name as the editor says it. */
const label = (name) => name[0].toUpperCase() + name.slice(1);
const FIELD = (name) => `(() => { const e = document.querySelector('.pdfe-overlay [data-field="${name}"]'); return { shown: e.value || e.textContent, invalid: e.hasAttribute("data-refused") && (e.matches("button") || e.getAttribute("aria-invalid") === "true"), title: e.title }; })()`;
/** Every notice drawn from here on, however briefly, in `window.__notices`. */
const WATCH_NOTICES = `(() => { window.__watch?.disconnect(); window.__notices = []; window.__watch = new MutationObserver(() => { const n = ${NOTICE}; if (n !== null && window.__notices.at(-1) !== n) window.__notices.push(n); }); window.__watch.observe(document.body, { childList: true, subtree: true, characterData: true }); return true; })()`;
const near = (a, b, eps = 1) => Math.abs(a - b) <= eps;
/** The rail's Outline rows as shown. */
const OUTLINE = `[...document.querySelectorAll(".pdfe-outline-go")].map((b) => ({ title: b.querySelector(".pdfe-outline-title").textContent, depth: b.dataset.depth, pad: parseFloat(getComputedStyle(b).paddingLeft), current: b.getAttribute("aria-current") }))`;
const fillOf = (sel) => `(() => { const e = document.querySelector(${J(sel)}); return e ? getComputedStyle(e).fill : null; })()`;

const RUN = (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "the prebuilt engine is not in the tree");

describe("Iter 3A PDF Acrobat parity in Chrome (a mouse)", { skip: RUN }, () => {
  test("Fill form: each field its document's own box, typed in place; a checkbox and a radio are one press", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const g = await page.run(FIELD_GEO);
      for (const [n, rect] of [["name", [120, 712, 360, 724]], ["city", [120, 692, 360, 704]], ["notes", [72, 560, 540, 660]], ["agree", [72, 518, 82 ,528]]]) {
        const f = g[n];
        assert.ok(f, `${n} is drawn`);
        assert.ok(near(f.x, rect[0] * g.k) && near(f.y, (792 - rect[3]) * g.k), `${n} stands where the document puts it: ${J(f)}`);
        assert.ok(near(f.w, (rect[2] - rect[0]) * g.k) && near(f.h, (rect[3] - rect[1]) * g.k), `${n} is the document's box, never grown: ${J(f)} at ${g.k}`);
        assert.ok(near(f.iw, f.w) && near(f.ih, f.h), `${n}'s control fills its box exactly`);
      }
      assert.equal(g.name.tap, false, "a pointer types in place");
      assert.equal(g.name.tag, "INPUT");
      assert.equal(g.notes.tag, "TEXTAREA");
      await page.click({ x: Math.round(g.name.cx), y: Math.round(g.name.cy) });
      await page.until(`document.activeElement?.dataset.field === "applicant.name"`);
      await page.type("Ada Lovelace");
      await page.key("Enter");
      await page.until(`window.__staged()`);
      await page.click({ x: Math.round(g.agree.cx), y: Math.round(g.agree.cy) });
      await page.until(`document.querySelector('[data-field="agree"] input').checked`);
      const premium = await page.run(`(() => { const r = document.querySelectorAll('.pdfe-overlay [data-field="plan"]')[1].getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await page.click(premium);
      await page.until(`document.querySelectorAll('.pdfe-overlay [data-field="plan"] input')[1].checked`);
      // No sheet for a pointer, and nothing of it left on the page.
      assert.equal(await page.run(`!!document.querySelector(".pdfe-fsheet, .pdfe-field-tap")`), false);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a value the engine refuses stays in its field, marked; the notice names the field and goes once it is put right", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const fill = async (name, words) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="${name}"]`));
        await page.until(`document.activeElement?.dataset.field === "${name}"`);
        await retype(page, words);
        await page.key("Enter");
      };
      await fill("applicant.city", "Tokyo 東京");
      await page.until(`${FIELD("applicant.city")}.invalid`);
      assert.deepEqual(await page.run(FIELD("applicant.city")), { shown: "Tokyo 東京", invalid: true, title: REFUSED });
      assert.equal(await page.run(NOTICE), `City not saved. ${REFUSED}`);
      assert.equal(await page.run(`window.__staged()`), false, "nothing was staged");

      // Another field filled well: its own, while the refused one keeps its words, its mark and the notice.
      await fill("applicant.name", "Ada");
      await page.until(`window.__staged()`);
      assert.deepEqual(await page.run(FIELD("applicant.name")), { shown: "Ada", invalid: false, title: "" });
      assert.deepEqual(await page.run(FIELD("applicant.city")), { shown: "Tokyo 東京", invalid: true, title: REFUSED });
      assert.equal(await page.run(NOTICE), `City not saved. ${REFUSED}`);

      // Undo of the name leaves the city's words alone.
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`${FIELD("applicant.name")}.shown === ""`);
      assert.equal((await page.run(FIELD("applicant.city"))).shown, "Tokyo 東京");

      // Put right: filled, no mark, no notice.
      await fill("applicant.city", "Tokyo");
      await page.until(`!${FIELD("applicant.city")}.invalid && window.__staged()`);
      assert.deepEqual(await page.run(FIELD("applicant.city")), { shown: "Tokyo", invalid: false, title: "" });
      assert.equal(await page.run(NOTICE), null);

      // Its page draws "Tokyo" too: a filled field covers it, refused or not; an empty one shows the page through.
      const ground = (name) => page.run(`getComputedStyle(document.querySelector('.pdfe-overlay [data-field="${name}"]')).backgroundColor`);
      assert.equal(await ground("applicant.city"), "rgb(237, 243, 255)");
      assert.notEqual(await ground("applicant.name"), "rgb(237, 243, 255)");

      // Refused, then back to its own value: nothing to say. Refused, then Undo of its own fill: the older value shows.
      await fill("applicant.city", "東");
      await page.until(`${FIELD("applicant.city")}.invalid`);
      await fill("applicant.city", "Tokyo");
      await page.until(`!${FIELD("applicant.city")}.invalid && ${NOTICE} === null`);
      await fill("applicant.city", "東");
      await page.until(`${FIELD("applicant.city")}.invalid`);
      assert.equal(await ground("applicant.city"), "rgb(237, 243, 255)", "the saved value never shows through a refused one");
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`!${FIELD("applicant.city")}.invalid && ${FIELD("applicant.city")}.shown === "" && ${NOTICE} === null`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a field's `/MaxLen` as the engine counts it: marks that aren't seen cost no letter its place, but in a password", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/limits.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const enter = async (name) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="${name}"]`));
        await page.until(`document.activeElement?.dataset.field === "${name}"`);
      };
      const held = () => page.run(`document.activeElement.value`);
      const select = (from, to = from) => page.run(`(document.activeElement.setSelectionRange(${from}, ${to}), true)`);
      for (const name of ["applicant.name", "notes"]) {
        await enter(name);
        for (const [given, kept] of [
          ["\u200EABCDEFGH", "\u200EABCDEFGH"],
          ["\u200EABCDEFGHI", "\u200EABCDEFGH"],
          ["می\u200Cخواهمتن", "می\u200Cخواهمت"],
          // A soft hyphen is seen.
          ["При\u00ADветАВГ", "При\u00ADветА"],
        ]) {
          await page.run(`(document.activeElement.select(), true)`);
          await page.paste(given);
          assert.equal(await held(), kept, `${name}: ${J(given)}`);
        }
        // Full: another letter goes nowhere, and what was cut is undone as a paste is.
        await page.type("Z");
        assert.equal(await held(), "При\u00ADветА");
        await page.command("undo");
        assert.equal(await held(), "می\u200Cخواهمت");
        // Put in the middle: what is put in is cut, never what follows it.
        await page.run(`(document.activeElement.select(), true)`);
        await page.type("ABCDEF");
        await select(2);
        await page.paste("xyz");
        assert.equal(await held(), "ABxyCDEF");
        assert.equal(await page.run(`document.activeElement.selectionStart`), 4);
        await select(2, 4);
        await page.compose("かきくけ");
        assert.equal(await held(), "ABかきCDEF", "an input method's words");
        await page.run(`(document.activeElement.select(), true)`);
        await page.paste("\u200EABCDEFGH");
        await page.run(`(document.activeElement.blur(), true)`);
        await page.until(`window.__staged() && !document.querySelector(".pdfe-overlay [data-refused]")`);
        assert.equal((await page.run(FIELD(name))).shown, "\u200EABCDEFGH");
      }
      await enter("applicant.city");
      await page.paste("\u200EABCDEFGH");
      assert.equal(await held(), "\u200EABCDEFG", "in a password each counts");
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a field already past its `/MaxLen` keeps its words: what is put in goes, never what was there; Enter in a full one keeps its undo", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      const open = async (file) => {
        await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: file });
        await chooseTool(page, "Fill form");
        await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      };
      const enter = async (name) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="${name}"]`));
        await page.until(`document.activeElement?.dataset.field === "${name}"`);
      };
      const held = () => page.run(`document.activeElement.value`);
      const select = (from, to = from) => page.run(`(document.activeElement.setSelectionRange(${from}, ${to}), true)`);
      const caret = () => page.run(`document.activeElement.selectionStart`);
      /** Among the field's first letters. */
      const among = (name) => page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="${name}"]').getBoundingClientRect(); return { x: r.left + 24, y: r.top + Math.min(r.height / 2, 9) }; })()`);
      const long = "ABCDEFGHIJKL";
      await open("/f/over.pdf");
      for (const name of ["applicant.name", "notes"]) {
        await enter(name);
        assert.equal(await held(), long);
        await select(2);
        await page.compose("かき");
        assert.deepEqual([await held(), await caret()], [long, 2], `${name}: composed`);
        await page.composeAndCancel("か");
        assert.deepEqual([await held(), await caret()], [long, 2], `${name}: composed and taken back`);
        await page.drop("wxyz", await among(name));
        assert.equal(await held(), long, `${name}: dropped`);
        await select(2);
        await page.type("Z");
        await page.paste("yz");
        assert.equal(await held(), long, `${name}: typed and pasted`);
        await page.run(`(document.activeElement.blur(), true)`);
        await new Promise((r) => setTimeout(r, 300));
        assert.equal(await page.run(`window.__staged()`), false, `${name}: nothing to save`);
        // Letters still go, though it stays too long.
        await enter(name);
        await select(3);
        await page.key("Backspace");
        assert.equal(await held(), "ABDEFGHIJKL");
        await page.run(`(document.activeElement.blur(), true)`);
        await page.until(`window.__staged()`);
        await page.run(`window.__btn("Undo").click()`);
        await page.until(`!window.__staged()`);
      }
      await open("/f/limits.pdf");
      for (const name of ["applicant.name", "notes"]) {
        await enter(name);
        await page.type("ABCDEF");
        await page.drop("wxyz", await among(name));
        assert.match(await held(), /^A.*wx.*F$/, `${name}: dropped among its letters`);
        assert.equal((await held()).replace("wx", ""), "ABCDEF", `${name}: only what was dropped is cut`);
      }
      await page.run(`(document.activeElement.select(), true)`);
      await page.type("ABCDEFGH");
      await page.key("Enter");
      assert.equal(await held(), "ABCDEFGH", "Enter in a full field");
      await page.command("undo");
      assert.notEqual(await held(), "ABCDEFGH", "what was typed is still undone");
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("words dragged within a field move, whatever its `/MaxLen`: none is lost, and its own undo puts them back", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      const held = () => page.run(`document.activeElement.value`);
      /** Where the focused field's letter `i` begins, on its first line. */
      const at = (i) => page.run(`(() => { const e = document.activeElement, s = getComputedStyle(e), r = e.getBoundingClientRect(), g = document.createElement("canvas").getContext("2d"); g.font = s.font; return { x: r.left + parseFloat(s.borderLeftWidth) + parseFloat(s.paddingLeft) + g.measureText(e.value.slice(0, ${i})).width, y: r.top + Math.min(r.height / 2, 9) }; })()`);
      for (const [file, was, moved] of [["/f/over.pdf", "ABCDEFGHIJKL", "ABEFGHIJKLCD"], ["/f/limits.pdf", "ABCDEFGH", "ABEFGHCD"]]) {
        await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: file });
        await chooseTool(page, "Fill form");
        await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
        for (const name of ["applicant.name", "notes"]) {
          await page.click(await centerOf(page, `.pdfe-overlay [data-field="${name}"]`));
          await page.until(`document.activeElement?.dataset.field === "${name}"`);
          if (file === "/f/limits.pdf") await page.type(was);
          assert.equal(await held(), was);
          await page.run(`(document.activeElement.setSelectionRange(2, 4), true)`);
          const [from, end] = [await at(3), await at(was.length)];
          await page.dragWords(from, { x: end.x + 3, y: end.y });
          assert.equal(await held(), moved, `${file} ${name}: moved`);
          for (let i = 0; i < 2 && (await held()) !== was; i++) await page.command("undo");
          assert.equal(await held(), was, `${file} ${name}: undone`);
          // What comes from elsewhere is still held to the limit.
          await page.drop("wxyz", await at(1));
          assert.equal(await held(), was, `${file} ${name}: dropped from elsewhere`);
        }
      }
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a value set while an input method composes (Revert) leaves the field's `/MaxLen` on for what is typed next", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/limits.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const held = () => page.run(`document.activeElement.value`);
      for (const name of ["applicant.name", "notes"]) {
        const enter = async () => {
          await page.click(await centerOf(page, `.pdfe-overlay [data-field="${name}"]`));
          await page.until(`document.activeElement?.dataset.field === "${name}"`);
        };
        await enter();
        await page.type("東");
        await page.run(`(document.activeElement.blur(), true)`);
        await page.until(`${FIELD(name)}.invalid`);
        await enter();
        await page.composing("か");
        assert.match(await held(), /か/);
        await page.run(`(document.querySelector(".pdfe-said .dlv-btn").click(), true)`);
        await page.until(`${FIELD(name)}.shown === "" && !${FIELD(name)}.invalid`);
        assert.equal(await page.run(`document.activeElement?.dataset.field`), name, "the keys stay in the field");
        await page.type("ABCDEFGHIJKL");
        assert.equal(await held(), "ABCDEFGH", `${name}: typed`);
        // And an input method's words after it.
        await page.run(`(document.activeElement.value = "AB", document.activeElement.setSelectionRange(2, 2), true)`);
        await page.composing("か");
        await page.run(`(document.activeElement.value = "ABCDEF", document.activeElement.setSelectionRange(2, 2), true)`);
        await page.compose("かきくけ");
        assert.equal(await held(), "ABかきCDEF", `${name}: composed`);
        await page.run(`(document.activeElement.select(), true)`);
        await page.type("Ada");
        await page.run(`(document.activeElement.blur(), true)`);
        await page.until(`window.__staged()`);
      }
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a field in two boxes: the one only passed through never puts its older value back, answered or refused", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/twice.pdf" });
      await chooseTool(page, "Fill form");
      const BOXES = `[...document.querySelectorAll('.pdfe-overlay [data-field="company"]')]`;
      await page.until(`${BOXES}.length === 2`);
      const shown = () => page.run(`${BOXES}.map((b) => b.value)`);
      const enter = async (i) => {
        await page.click(await page.run(`(() => { const r = ${BOXES}[${i}].getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`));
        await page.until(`document.activeElement === ${BOXES}[${i}]`);
      };
      /** Typed in the first box, the second entered, the engine's answer waited for (`answer`), the second left. */
      const through = async (words, answer) => {
        await enter(0);
        await retype(page, words);
        await enter(1);
        await page.until(answer);
        await new Promise((r) => setTimeout(r, 400));
        assert.equal(await page.run(`document.activeElement === ${BOXES}[1]`), true, "still in the second");
        await page.key("Enter");
        await new Promise((r) => setTimeout(r, 400));
      };
      await through("Acme", `window.__staged() && !document.querySelector(".pdfe-bar[data-busy]")`);
      assert.deepEqual(await shown(), ["Acme", "Acme"]);
      await through("東京", `${BOXES}[0].hasAttribute("data-refused")`);
      assert.deepEqual(await shown(), ["東京", "東京"], "the refused words kept");
      assert.equal(await page.run(`${BOXES}.every((b) => b.hasAttribute("data-refused"))`), true, "and marked");
      assert.equal(await page.run(NOTICE), `Company not saved. ${REFUSED}`);
      // Typed in the second, it is an entry like any other; one Undo each, so nothing else was staged.
      await enter(1);
      await retype(page, "Globex");
      await page.key("Enter");
      await page.until(`${BOXES}.every((b) => b.value === "Globex" && !b.hasAttribute("data-refused"))`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`${BOXES}.every((b) => b.value === "Acme")`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`${BOXES}.every((b) => b.value === "") && !window.__staged()`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("two fields refused: the notice names one until neither is; dismissed, it stays so; a value on its way is not said unsaved", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const said = (name) => `${label(name)} not saved. ${REFUSED}`;
      const fill = async (name, words) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="applicant.${name}"]`));
        await page.until(`document.activeElement?.dataset.field === "applicant.${name}"`);
        await retype(page, words);
        await page.key("Enter");
      };
      const refuse = async (name, words = "東京") => {
        await fill(name, words);
        await page.until(`${FIELD(`applicant.${name}`)}.invalid && ${NOTICE} === ${J(said(name))}`);
      };
      const right = async (name, words) => {
        await fill(name, words);
        await page.until(`!${FIELD(`applicant.${name}`)}.invalid && ${FIELD(`applicant.${name}`)}.shown === ${J(words)}`);
      };

      // The later one put right: the first, still unsaved, is named again; then nothing is left to say.
      await refuse("city");
      await refuse("name");
      await right("name", "Ada");
      assert.equal(await page.run(NOTICE), said("city"));
      assert.deepEqual(await page.run(FIELD("applicant.city")), { shown: "東京", invalid: true, title: REFUSED });
      await right("city", "Tokyo");
      assert.equal(await page.run(NOTICE), null);

      // Undo of the later one's own value hands the notice on too.
      await refuse("name");
      await refuse("city");
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`!${FIELD("applicant.city")}.invalid && ${NOTICE} === ${J(said("name"))}`);

      // Dismissed, the name's notice doesn't come back when the city's goes.
      await page.run(`window.__btn("Dismiss").click()`);
      await page.until(`${NOTICE} === null`);
      await refuse("city");
      await right("city", "Kyoto");
      assert.equal(await page.run(NOTICE), null);
      assert.equal((await page.run(FIELD("applicant.name"))).invalid, true, "still marked");

      // Both put right in one go, before the engine answers either: neither is said unsaved on the way.
      for (const order of [["name", "city"], ["city", "name"]]) {
        // (Another value than the one dismissed above, which would say nothing again.)
        await refuse("name", "東京都");
        await refuse("city", "東京都");
        await page.run(WATCH_NOTICES);
        await page.run(`(() => { for (const n of ${J(order)}) { const e = document.querySelector('.pdfe-overlay [data-field="applicant.' + n + '"]'); e.value = "Osaka " + ${J(order[0])}; e.dispatchEvent(new InputEvent("input", { bubbles: true })); e.dispatchEvent(new FocusEvent("blur")); } return true; })()`);
        await page.until(`!${FIELD("applicant.name")}.invalid && !${FIELD("applicant.city")}.invalid`);
        assert.equal(await page.run(NOTICE), null);
        assert.deepEqual(await page.run(`window.__notices`), [], order.join(", "));
      }
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("Revert gives a refused field its saved value back, with nothing retyped; Dismiss puts away only the notice it was pressed on", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const said = (name) => `${label(name)} not saved. ${REFUSED}`;
      const at = (name) => centerOf(page, `.pdfe-overlay [data-field="applicant.${name}"]`);
      const inField = (name) => `document.activeElement?.dataset.field === "applicant.${name}"`;
      const enter = async (name) => {
        await page.click(await at(name));
        await page.until(inField(name));
      };
      const fill = async (name, words) => {
        await enter(name);
        await retype(page, words);
        await page.key("Enter");
        await page.until(`${FIELD(`applicant.${name}`)}.shown === ${J(words)} && !document.querySelector(".pdfe-bar[data-busy]")`);
      };
      const refuse = async (name, words = "東京") => {
        await fill(name, words);
        await page.until(`${FIELD(`applicant.${name}`)}.invalid && ${NOTICE} === ${J(said(name))}`);
      };
      const own = (shown) => ({ shown, invalid: false, title: "" });
      const REVERT = ".pdfe-said .dlv-btn";
      const DISMISS = '.pdfe-said [aria-label="Dismiss"]';
      /** Time for an answer that would bring a notice back. */
      const answered = () => new Promise((r) => setTimeout(r, 400));
      await fill("name", "Ada");
      await fill("city", "Tokyo");

      // One line, its buttons at its end, named for the field.
      await refuse("name");
      const line = await page.run(`(() => { const b = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, w: r.width, h: r.height }; }; return { line: b(".pdfe-said"), words: b(".pdfe-said-t"), revert: b(${J(REVERT)}), dismiss: b(${J(DISMISS)}), label: document.querySelector(${J(REVERT)}).getAttribute("aria-label"), radius: getComputedStyle(document.querySelector(${J(REVERT)})).borderTopLeftRadius }; })()`);
      assert.equal(line.label, "Revert Name");
      assert.equal(line.radius, "999px");
      assert.equal(line.line.h, 36, J(line));
      assert.equal(line.words.h, 20, "what and why on one line");
      assert.ok(line.words.right <= line.revert.left && line.revert.right <= line.dismiss.left && near(line.line.right - line.dismiss.right, 4), J(line));

      // Pressed: its own value back, the notice gone, and the step before it still the one Undo takes.
      await page.click(await centerOf(page, REVERT));
      await page.until(`${NOTICE} === null`);
      assert.deepEqual(await page.run(FIELD("applicant.name")), own("Ada"));
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`${FIELD("applicant.city")}.shown === ""`);
      assert.deepEqual(await page.run(FIELD("applicant.name")), own("Ada"));
      await fill("city", "Tokyo");

      // A double press reverts one field: the next one named under it keeps its words.
      await refuse("city");
      await refuse("name");
      await page.doubleClick(await centerOf(page, REVERT));
      await page.until(`${NOTICE} === ${J(said("city"))}`);
      await answered();
      assert.deepEqual(await page.run(FIELD("applicant.name")), own("Ada"));
      assert.deepEqual(await page.run(FIELD("applicant.city")), { shown: "東京", invalid: true, title: REFUSED });

      // Over words being typed: they are never saved on the way, and the keys stay in the field.
      await refuse("name");
      await enter("name");
      await retype(page, "Grace");
      await page.click(await centerOf(page, REVERT));
      await page.until(`${NOTICE} === ${J(said("city"))}`);
      assert.equal(await page.run(`${inField("name")} && document.activeElement.value`), "Ada");
      await page.key("Tab");
      await answered();
      assert.deepEqual(await page.run(FIELD("applicant.name")), own("Ada"));

      // From the keyboard, the last notice gone with its button: the keys go to the field.
      await page.run(`(document.querySelector(${J(REVERT)}).focus(), true)`);
      await page.key("Enter");
      await page.until(`${NOTICE} === null && ${inField("city")}`);
      assert.deepEqual(await page.run(FIELD("applicant.city")), own("Tokyo"));

      // Dismiss pressed straight from a corrected field: the press saves it, and the notice that takes its place stays.
      await refuse("city");
      await refuse("name");
      await enter("name");
      await retype(page, "Grace");
      const x = await centerOf(page, DISMISS);
      await page.press(x);
      await page.until(`${NOTICE} === ${J(said("city"))}`);
      await page.release(x);
      await page.until(`!${FIELD("applicant.name")}.invalid && ${FIELD("applicant.name")}.shown === "Grace"`);
      await answered();
      assert.equal(await page.run(NOTICE), said("city"), "never read, so never dismissed");
      await page.click(await centerOf(page, DISMISS));
      await page.until(`${NOTICE} === null`);

      // Dismissed: passing through the field says nothing again; another refused value does.
      await page.run(WATCH_NOTICES);
      await enter("city");
      await page.key("Tab");
      await answered();
      assert.deepEqual(await page.run(`window.__notices`), []);
      assert.equal((await page.run(FIELD("applicant.city"))).invalid, true, "still marked");
      await refuse("city", "東");
      // Dismissed with the cursor in the field, which the press leaves and submits again.
      await enter("city");
      await page.click(await centerOf(page, DISMISS));
      await page.until(`${NOTICE} === null`);
      await page.run(WATCH_NOTICES);
      await answered();
      assert.deepEqual(await page.run(`window.__notices`), []);
      assert.deepEqual(page.said, []);

      // Two fields that read the same: Revert is for the one the notice is about.
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/parties.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const put = async (field, words) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="${field}"]`));
        await page.until(`document.activeElement?.dataset.field === "${field}"`);
        await retype(page, words);
        await page.key("Enter");
        await page.until(`${FIELD(field)}.shown === ${J(words)} && !document.querySelector(".pdfe-bar[data-busy]")`);
      };
      for (const [field, words] of [["applicant.name", "Ada"], ["recipient.name", "Grace"], ["applicant.name", "東京"], ["recipient.name", "東京"]]) await put(field, words);
      await page.until(`${FIELD("recipient.name")}.invalid && ${NOTICE} === ${J(said("name"))}`);
      await page.click(await centerOf(page, REVERT));
      await page.until(`!${FIELD("recipient.name")}.invalid`);
      assert.deepEqual(await page.run(FIELD("recipient.name")), own("Grace"));
      assert.deepEqual(await page.run(FIELD("applicant.name")), { shown: "東京", invalid: true, title: REFUSED });
      assert.equal(await page.run(NOTICE), said("name"), "the applicant's now");
      await answered();
      await page.click(await centerOf(page, REVERT));
      await page.until(`${NOTICE} === null`);
      assert.deepEqual(await page.run(FIELD("applicant.name")), own("Ada"));
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("the words Revert took back, typed again before the engine has answered the first ones, are refused for themselves", async () => {
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      // The engine can be made slow to hear: every request to it waits `__slow` ms.
      await page.run(`(() => { const post = Worker.prototype.postMessage; window.__slow = 0; Worker.prototype.postMessage = function (...a) { if (window.__slow) setTimeout(() => post.apply(this, a), window.__slow); else post.apply(this, a); }; return true; })()`);
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const CITY = FIELD("applicant.city");
      const REVERT = ".pdfe-said .dlv-btn";
      const refused = `${CITY}.invalid && ${CITY}.shown === "東京" && ${NOTICE} === ${J(`City not saved. ${REFUSED}`)}`;
      const inCity = `document.activeElement?.dataset.field === "applicant.city"`;
      const enter = async () => {
        await page.click(await centerOf(page, '.pdfe-overlay [data-field="applicant.city"]'));
        await page.until(inCity);
      };
      const put = async (words) => {
        await enter();
        await retype(page, words);
        await page.key("Enter");
      };
      await put("Tokyo");
      await page.until(`${CITY}.shown === "Tokyo" && !document.querySelector(".pdfe-bar[data-busy]")`);
      await put("東京");
      await page.until(refused);

      // The field left for Revert tries its words again, and Revert takes them back on their way.
      await enter();
      await page.run(`(window.__slow = 1500, document.querySelector(${J(REVERT)}).focus(), true)`);
      await page.key("Enter");
      await page.until(`${NOTICE} === null && ${inCity} && ${CITY}.shown === "Tokyo"`);
      await retype(page, "東京");
      await page.key("Enter");
      assert.equal(await page.run(`!!document.querySelector(".pdfe-bar[data-busy]")`), true, "the first ones are still on their way");
      await page.until(refused);

      await page.run(`(window.__slow = 0, true)`);
      await page.click(await centerOf(page, REVERT));
      await page.until(`${NOTICE} === null`);
      assert.deepEqual(await page.run(CITY), { shown: "Tokyo", invalid: false, title: "" });
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("Ink: a smooth path, Solid or Marker (40%), the chosen stroke restyled between them", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "light", fileUrl: "/f/report.pdf" });
      await chooseTool(page, "Draw", "Pen");
      await page.until(`!!window.__btn("Marker")`);
      assert.equal(await page.run(`window.__btn("Solid").getAttribute("aria-checked")`), "true", "Solid at first");
      await page.run(`window.__btn("Marker").click()`);
      await page.until(`window.__btn("Marker").getAttribute("aria-checked") === "true"`);
      const pts = [];
      for (let i = 0; i <= 12; i++) pts.push(await pagePoint(page, 0.15 + i * 0.05, 0.3 + (i % 2 ? 0.04 : 0)));
      await page.drag(pts);
      await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"] path.pdfe-ink-path')`);
      const ink = await page.run(`(() => {
        const g = document.querySelector('.pdfe-objs g[data-kind="ink"]');
        const path = g.querySelector("path.pdfe-ink-path");
        return { d: path.getAttribute("d"), polylines: g.querySelectorAll("polyline").length, opacity: getComputedStyle(g.querySelector(".pdfe-o-ink")).opacity, cap: getComputedStyle(path).strokeLinecap, join: getComputedStyle(path).strokeLinejoin };
      })()`);
      assert.match(ink.d, /^M[\d.]+ [\d.]+L[\d.]+ [\d.]+(Q[\d.]+ [\d.]+ [\d.]+ [\d.]+)+L[\d.]+ [\d.]+$/, ink.d);
      assert.equal(ink.polylines, 0);
      assert.equal(ink.opacity, "0.4", "a marker: the page reads through it");
      assert.deepEqual([ink.cap, ink.join], ["round", "round"]);
      // The stroke chosen in Select: its nib in the row, and Solid makes it opaque (one step).
      await page.run(`window.__btn("Select").click()`);
      await page.until(`!!document.querySelector('.pdfe-obj[data-kind="ink"]')`);
      const at = await page.run(`(() => { const r = document.querySelector('.pdfe-obj[data-kind="ink"]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      // A press on the stroke itself (a box around a zigzag holds the page between its lines too).
      await page.click(pts[6]);
      await page.until(`document.querySelector('.pdfe-obj[data-kind="ink"]')?.hasAttribute("data-selected")`).catch(() => page.click(at));
      await page.until(`window.__btn("Marker")?.getAttribute("aria-checked") === "true"`);
      await page.run(`window.__btn("Solid").click()`);
      await page.until(`getComputedStyle(document.querySelector('.pdfe-objs g[data-kind="ink"] .pdfe-o-ink')).opacity === "1"`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`getComputedStyle(document.querySelector('.pdfe-objs g[data-kind="ink"] .pdfe-o-ink')).opacity === "0.4"`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("Redact: Preview draws the staged areas solid black and back; pointed at, an area blacks out", async () => {
    // A mouse that hovers, said outright: a headless shell may report no pointer that hovers at all.
    const h = await harness(FINE_FLAGS);
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      await chooseTool(page, "Redact");
      await page.until(`!!window.__btn("Preview")`);
      assert.equal(await page.run(`window.__btn("Preview").disabled`), true, "nothing to preview yet");
      const a = await pagePoint(page, 0.1, 0.1);
      const b = await pagePoint(page, 0.6, 0.14);
      await page.drag([a, await pagePoint(page, 0.3, 0.12), b]);
      const box = ".pdfe-live .pdfe-redact:not([data-draft])";
      await page.until(`!!document.querySelector(${J(box)}) && !window.__btn("Preview").disabled`);
      // The mouse let go over the area it drew: away first, so the area is at rest.
      await page.hover(await pagePoint(page, 0.9, 0.9));
      // Read once its fade (120ms) has run: never a colour on the way.
      const still = `document.getAnimations().every((a) => a.playState !== "running")`;
      await page.until(`${fillOf(box)} !== "rgb(0, 0, 0)" && ${still}`);
      const rest = await page.run(fillOf(box));
      assert.notEqual(rest, "rgb(0, 0, 0)", "red outlines at rest");
      // Pointed at: black, as Save leaves it.
      assert.equal(await page.run(`matchMedia("(hover: hover)").matches`), true, "a mouse that hovers");
      const over = await pagePoint(page, 0.35, 0.12);
      await page.hover(over);
      await page.until(`${fillOf(box)} === "rgb(0, 0, 0)"`).catch(async (e) => {
        throw new Error(`${e.message}\nunder the mouse: ${await page.run(`(() => { const e = document.elementFromPoint(${over.x}, ${over.y}); return (e?.getAttribute("class") ?? e?.tagName) + " · hovered: " + [...document.querySelectorAll(":hover")].map((x) => x.getAttribute("class") ?? x.tagName).join(" > "); })()`)}`);
      });
      await page.hover(await pagePoint(page, 0.9, 0.9));
      await page.until(`${fillOf(box)} === ${J(rest)} && ${still}`);
      await page.run(`window.__btn("Preview").click()`);
      await page.until(`window.__btn("Preview").getAttribute("aria-pressed") === "true" && document.querySelector(".pdfe-overlay").hasAttribute("data-redact-preview")`);
      await page.until(`${fillOf(box)} === "rgb(0, 0, 0)"`);
      await page.run(`window.__btn("Preview").click()`);
      await page.until(`${fillOf(box)} === ${J(rest)} && ${still}`);
      // P2-1: Preview goes with Redact's row. On, then another tool: no black mask rides it, and Redact comes back off.
      const overlay = `document.querySelector(".pdfe-overlay")`;
      await page.run(`window.__btn("Preview").click()`);
      await page.until(`${overlay}.hasAttribute("data-redact-preview")`);
      await page.run(`window.__btn("Select").click()`);
      await page.until(`${overlay}.dataset.tool === "select" && !${overlay}.hasAttribute("data-redact-preview") && ${fillOf(box)} === ${J(rest)} && ${still}`);
      await chooseTool(page, "Redact");
      await page.until(`window.__btn("Preview")?.getAttribute("aria-pressed") === "false"`);
      // On, then the last area undone: off with it, never waiting black for the next area drawn.
      await page.run(`window.__btn("Preview").click()`);
      await page.until(`${overlay}.hasAttribute("data-redact-preview")`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`!document.querySelector(${J(box)}) && window.__btn("Preview").disabled && window.__btn("Preview").getAttribute("aria-pressed") === "false" && !${overlay}.hasAttribute("data-redact-preview")`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("the rail: Pages | Outline where the PDF has bookmarks, an entry goes to its page; none, no switch", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/form.pdf" });
      await page.until(`!!document.querySelector(".pdfe-rail-toggle")`);
      await page.click(await centerOf(page, ".pdfe-rail-toggle"));
      await page.until(`!!document.querySelector(".pdfe-rail-tabs")`);
      const head = await page.run(`(() => ({ w: Math.round(document.querySelector(".pdfe-rail").getBoundingClientRect().width), tabs: [...document.querySelectorAll(".pdfe-rail-tab")].map((t) => [t.textContent, t.getAttribute("aria-selected")]), radius: getComputedStyle(document.querySelector(".pdfe-rail-tab")).borderTopLeftRadius, pagesShown: !document.querySelector(".pdfe-rail-list").hidden, outlineShown: !document.querySelector(".pdfe-outline").hidden }))()`);
      assert.deepEqual(head.tabs, [["Pages", "true"], ["Outline", "false"]]);
      assert.equal(head.w, 184, "a little wider for the bookmarks' titles");
      assert.equal(head.radius, "999px", "a pill");
      assert.deepEqual([head.pagesShown, head.outlineShown], [true, false]);
      await page.click(await centerOf(page, '.pdfe-rail-tab[data-tab="outline"]'));
      await page.until(`!document.querySelector(".pdfe-outline").hidden && document.querySelector(".pdfe-rail-list").hidden`);
      const rows = await page.run(OUTLINE);
      assert.deepEqual(rows.map((r) => [r.title, r.depth]), [["Application", "1"], ["Terms", "2"], ["Chapter 2: Pricing", "1"], ["Appendix", "1"]]);
      assert.ok(rows[1].pad > rows[0].pad + 8, "Terms stands in under Application");
      assert.equal(rows.find((r) => r.current)?.title, "Terms", "the section being read");
      await page.click(await centerOf(page, '.pdfe-outline-item:nth-child(4) .pdfe-outline-go'));
      await page.until(`document.querySelector(".dla-pageno input")?.value === "3"`);
      await page.until(`(${OUTLINE}).find((r) => r.current)?.title === "Appendix"`);
      // The tabs by keys: an arrow goes back to Pages.
      await page.run(`document.querySelector('.pdfe-rail-tab[data-tab="outline"]').focus()`);
      await page.key("ArrowLeft");
      await page.until(`document.querySelector('.pdfe-rail-tab[data-tab="pages"]').getAttribute("aria-selected") === "true" && document.activeElement === document.querySelector('.pdfe-rail-tab[data-tab="pages"]') && !document.querySelector(".pdfe-rail-list").hidden`);
      // A PDF with no bookmarks: the slim rail, no switch.
      await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      await page.click(await centerOf(page, ".pdfe-rail-toggle"));
      await page.until(`document.querySelectorAll(".pdfe-rail-item").length === 5`);
      assert.equal(await page.run(`!!document.querySelector(".pdfe-rail-tabs, .pdfe-outline")`), false);
      assert.equal(await page.run(`Math.round(document.querySelector(".pdfe-rail").getBoundingClientRect().width)`), 136);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

describe("Iter 3A PDF form under a finger (a phone)", { skip: RUN }, () => {
  test("the sheet holds a field to its `/MaxLen` as the page does", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(390, 844, true);
      await openEditor(page, { placement: "mobile", theme: "dark", fileUrl: "/f/limits.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      await page.click(await centerOf(page, '.pdfe-overlay [data-field="applicant.name"]'));
      await page.until(`${SHEET}?.name === "Name" && ${SHEET}.focused`);
      await page.paste("\u200EABCDEFGHI");
      await page.type("Z");
      assert.equal((await page.run(SHEET)).value, "\u200EABCDEFGH");
      await page.run(`(document.activeElement.select(), true)`);
      await page.compose("かきくけこさしすせそ");
      assert.equal((await page.run(SHEET)).value, "かきくけこさしす");
      await retype(page, "\u200EABCDEFGH");
      await page.click(await centerOf(page, ".pdfe-fsheet-done"));
      await page.until(`!document.querySelector(".pdfe-fsheet") && ${tapText("applicant.name")} === "\u200EABCDEFGH"`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });

  test("a small field opens the foot's sheet in the tap: focused, Prev and Next, Done; Escape keeps the field", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(390, 844, true);
      await openEditor(page, { placement: "mobile", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const g = await page.run(FIELD_GEO);
      assert.ok(g.name.h < 24 && near(g.name.h, 12 * g.k), `a 12pt field stays 12pt on a phone (${g.name.h}px), never a 44px blob`);
      assert.equal(g.name.tap, true, "too short for a finger's words: filled in the sheet");
      assert.equal(g.notes.tag, "TEXTAREA", "a tall field is typed in place");
      assert.ok(g.notes.h >= 24);
      assert.ok(near(g.agree.h, 10 * g.k) && near(g.agree.ih, 10 * g.k), `the checkbox keeps its 10pt box: ${J(g.agree)}`);
      // Its reach: 15px beside the box (past what is drawn) still takes the tap, and goes to the box nearest it, never to
      // the radio a line under it whose own reach overlaps there.
      const off = { x: Math.round(g.agree.cx + 15), y: Math.round(g.agree.cy) };
      assert.ok(await page.run(`!!document.elementFromPoint(${off.x}, ${off.y})?.closest(".pdfe-check")`), "the tap lands in a box's reach");
      const reach = await page.run(`(() => { const a = getComputedStyle(document.querySelector('[data-field="agree"]'), "::after"); return { w: parseFloat(a.width), h: parseFloat(a.height) }; })()`);
      assert.ok(reach.w >= 43.5 && reach.h >= 43.5, `a 44px reach: ${J(reach)}`);
      await page.click(off);
      await page.until(`document.querySelector('[data-field="agree"] input').checked`);
      assert.equal(await page.run(`[...document.querySelectorAll('.pdfe-overlay [data-field="plan"] input')].some((i) => i.checked)`), false, "the radio under it is left alone");
      // Under the radio, nearer it than the checkbox: the radio.
      const basic = await page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="plan"]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2 + 15), y: Math.round(r.top + r.height / 2 + 4) }; })()`);
      await page.click(basic);
      await page.until(`document.querySelectorAll('.pdfe-overlay [data-field="plan"] input')[0].checked`);
      assert.equal(await page.run(`document.querySelector('[data-field="agree"] input').checked`), true, "the checkbox stays as it was");

      // The name: tapped, the sheet is up with its field focused. A step staged just before (Premium, still on its
      // way to the engine) never writes the field's old value back over what is typed.
      const premium = await page.run(`(() => { const r = document.querySelectorAll('.pdfe-overlay [data-field="plan"]')[1].getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await page.click(premium);
      await page.click({ x: Math.round(g.name.cx), y: Math.round(g.name.cy) });
      await page.until(`!!document.querySelector(".pdfe-fsheet") && document.activeElement?.matches("[data-fsheet-input]")`);
      const sheet = await page.run(`(() => {
        const s = document.querySelector(".pdfe-fsheet").getBoundingClientRect();
        const i = document.activeElement;
        return { name: document.querySelector(".pdfe-fsheet-name").textContent, count: document.querySelector(".pdfe-fsheet-count")?.textContent, font: getComputedStyle(i).fontSize, ih: i.getBoundingClientRect().height, left: s.left, right: s.right, bottom: s.bottom, vw: innerWidth, vh: innerHeight, editing: document.querySelector('.pdfe-overlay [data-field="applicant.name"]').hasAttribute("data-editing"), prev: document.querySelector('.pdfe-fsheet [aria-label="Previous field"]').disabled };
      })()`);
      assert.equal(sheet.name, "Name");
      assert.equal(sheet.count, "1 / 3");
      assert.equal(sheet.font, "13px", "in the interface's own type");
      assert.ok(sheet.ih >= 43.5);
      assert.ok(sheet.left >= -0.5 && sheet.right <= sheet.vw + 0.5 && sheet.bottom <= sheet.vh + 0.5, `inside the screen: ${J(sheet)}`);
      assert.equal(sheet.editing, true, "the field on the page is marked while it is filled");
      assert.equal(sheet.prev, true);
      await page.type("Ada Lovelace");
      assert.equal(await page.run(`document.activeElement.value`), "Ada Lovelace");
      // Next: the city, the field still focused (the keyboard stays up), the name staged.
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
      await page.until(`document.querySelector(".pdfe-fsheet-name")?.textContent === "City" && document.activeElement?.matches("[data-fsheet-input]")`);
      assert.equal(await page.run(`document.querySelector(".pdfe-fsheet-count").textContent`), "2 / 3");
      await page.until(`document.querySelector('.pdfe-overlay [data-field="applicant.name"]').textContent === "Ada Lovelace"`);
      await page.type("Tallinn");
      await page.click(await centerOf(page, ".pdfe-fsheet-done"));
      await page.until(`!document.querySelector(".pdfe-fsheet") && document.querySelector('.pdfe-overlay [data-field="applicant.city"]').textContent === "Tallinn"`);
      // Escape: the sheet goes and the field is as it was.
      await page.click({ x: Math.round(g.name.cx), y: Math.round(g.name.cy) });
      await page.until(`document.activeElement?.matches("[data-fsheet-input]")`);
      await page.type(" X");
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-fsheet")`);
      assert.equal(await page.run(`document.querySelector('.pdfe-overlay [data-field="applicant.name"]').textContent`), "Ada Lovelace");
      // Undo walks the fields back one at a time.
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`document.querySelector('.pdfe-overlay [data-field="applicant.city"]').textContent === ""`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

/** The sheet's state: its field's name, its value, where it stands, and whether the keys are in its field. */
const SHEET = `(() => {
  const s = document.querySelector(".pdfe-fsheet");
  if (!s) return null;
  const i = s.querySelector("[data-fsheet-input]");
  return { name: s.querySelector(".pdfe-fsheet-name")?.textContent, tag: i?.tagName, value: i?.value, focused: document.activeElement === i, top: s.getBoundingClientRect().top };
})()`;
const tapText = (name) => `(document.querySelector('.pdfe-overlay [data-field="${name}"]')?.textContent ?? null)`;
const boxOfField = (page, name) => page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="${name}"]').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2, bottom: r.bottom }; })()`);
/** All of the sheet's field chosen, then `words` typed over it. */
const retype = async (page, words) => {
  await page.run(`(document.activeElement.select?.(), true)`);
  await page.type(words);
};

describe("Iter 3A Step 4: a form under a finger (an iPad), field by field", { skip: RUN }, () => {
  test("P1-1, P2-2, P2-3, M4-M6: boxes never take a field's tap; the field stands clear of the sheet; each draft lands in its own field", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(1180, 820, true);
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/w9.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const biz = await boxOfField(page, "business");
      const ind = await boxOfField(page, "individual");
      assert.ok(biz.h < 24, `a 12pt field under a finger is filled in the sheet (${biz.h}px)`);

      // P1-1: the business name's lower edge, right over the box under it (inside that box's 44px reach): the name.
      const edge = { x: Math.round(ind.cx), y: Math.round(biz.bottom - 2) };
      assert.ok(edge.y > ind.cy - 22, "the tap is inside the box's reach");
      await page.click(edge);
      await page.until(`${SHEET}?.name === "Business" && ${SHEET}.focused`);
      assert.equal(await page.run(`[...document.querySelectorAll(".pdfe-overlay .pdfe-check input")].some((i) => i.checked)`), false, "no box ticked");

      // M6: an IME's Enter (a conversion confirmed) is the IME's, never Next.
      await page.type("Acme");
      await page.run(`(document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true })), true)`);
      assert.equal((await page.run(SHEET)).name, "Business");
      // Enter: Next (the name staged), to the state, a choice.
      await page.key("Enter");
      await page.until(`${SHEET}?.name === "State" && ${SHEET}.tag === "SELECT" && ${SHEET}.focused`);
      await page.until(`${tapText("business")} === "Acme"`);
      assert.ok((await page.run(`document.querySelectorAll(".pdfe-fsheet select option").length`)) >= 4, "the choice's options are offered");
      await page.run(`(() => { const s = document.querySelector(".pdfe-fsheet select"); s.value = "NY"; s.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
      await page.until(`${tapText("state")} === "NY"`);
      // P2-2: Next to the date at the page's foot: scrolled clear above the sheet.
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
      await page.until(`${SHEET}?.name === "Date" && ${SHEET}.focused`);
      await page.until(`(() => { const f = document.querySelector('.pdfe-overlay [data-field="date"]').getBoundingClientRect(); const s = document.querySelector(".pdfe-fsheet").getBoundingClientRect(); const v = document.querySelector(".dla-pdf-view").getBoundingClientRect(); return f.bottom < s.top && f.top >= v.top; })()`);
      // Enter on the last field: Done.
      await page.type("2026-12-20");
      await page.key("Enter");
      await page.until(`!document.querySelector(".pdfe-fsheet") && ${tapText("date")} === "2026-12-20"`);
      // M4: what is filled is in the field's name for assistive tech.
      assert.equal(await page.run(`document.querySelector('.pdfe-overlay [data-field="date"]').getAttribute("aria-label")`), "Date: 2026-12-20");

      // P2-3 (a): typed into the name, then another field tapped straight away (no blur, as iOS can): the name gets it.
      await page.run(`(document.querySelector('.pdfe-overlay [data-field="business"]').scrollIntoView({ block: "center" }), true)`);
      await page.click(await centerOf(page, '.pdfe-overlay [data-field="business"]'));
      await page.until(`${SHEET}?.name === "Business" && ${SHEET}.value === "Acme" && ${SHEET}.focused`);
      await retype(page, "Beta Co");
      await page.run(`(document.querySelector('.pdfe-overlay [data-field="state"]').click(), true)`);
      await page.until(`${SHEET}?.name === "State" && ${SHEET}.value === "NY"`);
      await page.until(`${tapText("business")} === "Beta Co" && ${tapText("state")} === "NY"`);
      // P2-3 (b): typed, then another tool: staged before the sheet goes.
      await page.run(`(document.querySelector('.pdfe-overlay [data-field="business"]').click(), true)`);
      await page.until(`${SHEET}?.name === "Business" && ${SHEET}.focused`);
      await retype(page, "Gamma Ltd");
      await page.run(`window.__btn("Select").click()`);
      await page.until(`!document.querySelector(".pdfe-fsheet")`);
      await chooseTool(page, "Fill form");
      await page.until(`${tapText("business")} === "Gamma Ltd"`);

      // M6: pulled down by its grab bar, the sheet goes and keeps what was typed.
      await page.click(await centerOf(page, '.pdfe-overlay [data-field="business"]'));
      await page.until(`${SHEET}?.name === "Business" && ${SHEET}.focused`);
      await retype(page, "Delta");
      await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
      const grab = await page.run(`(() => { const r = document.querySelector(".pdfe-fsheet .pdfe-grab").getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await page.touchDrag([grab, ...[20, 60, 110, 170, 240].map((d) => ({ x: grab.x, y: grab.y + d }))]);
      await page.until(`!document.querySelector(".pdfe-fsheet")`, 5_000);
      await page.until(`${tapText("business")} === "Delta"`);

      // M5: pages rearranged while the sheet is up: it closes (what was typed staged first), the fields stand aside.
      await page.click(await centerOf(page, '.pdfe-overlay [data-field="business"]'));
      await page.until(`${SHEET}?.name === "Business"`);
      await retype(page, "Epsilon");
      // A real press on the bar (the field lets go first, so the name is staged before the turn).
      await page.click(await centerOf(page, '.pdfe-bar button[aria-label="Turn page right"]'));
      await page.until(`!document.querySelector(".pdfe-fsheet") && !document.querySelector('.pdfe-overlay [data-field="business"]')`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`${tapText("business")} === "Epsilon"`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

describe("A refused form value under a finger (a phone)", { skip: RUN }, () => {
  test("the page keeps it and names its field; the sheet opens with it again and says why; put right, all of it goes", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(390, 844, true);
      await openEditor(page, { placement: "mobile", theme: "dark", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const why = `(document.querySelector(".pdfe-fsheet-why")?.textContent ?? null)`;
      const open = async (name) => {
        await page.click(await centerOf(page, `.pdfe-overlay [data-field="applicant.${name}"]`));
        await page.until(`${SHEET}?.name === ${J(label(name))} && ${SHEET}.focused`);
      };
      const done = async () => {
        await page.click(await centerOf(page, ".pdfe-fsheet-done"));
        await page.until(`!document.querySelector(".pdfe-fsheet")`);
      };
      await open("name");
      await page.type("東京 Trading");
      // Next goes on at once (the keys stay up): the name is named by the notice, and the city's sheet says nothing of it.
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
      await page.until(`${SHEET}?.name === "City" && ${SHEET}.focused`);
      await page.until(`${NOTICE} === ${J(`Name not saved. ${REFUSED}`)}`);
      assert.equal(await page.run(why), null);
      assert.deepEqual(await page.run(FIELD("applicant.name")), { shown: "東京 Trading", invalid: true, title: REFUSED });
      assert.equal(await page.run(`document.querySelector('.pdfe-overlay [data-field="applicant.name"]').getAttribute("aria-label")`), "Name: 東京 Trading, not saved");

      // Prev: what was typed is there to put right, with the reason, said once (the notice stands aside).
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Previous field"]'));
      await page.until(`${SHEET}?.name === "Name" && ${SHEET}.value === "東京 Trading"`);
      assert.equal(await page.run(why), `Not saved. ${REFUSED}`);
      assert.equal(await page.run(NOTICE), null);
      assert.ok(await page.run(`(() => { const i = document.querySelector("[data-fsheet-input]"); return i.getAttribute("aria-invalid") === "true" && document.getElementById(i.getAttribute("aria-describedby"))?.matches(".pdfe-fsheet-why"); })()`));
      const at = await page.run(`(() => { const w = document.querySelector(".pdfe-fsheet-why").getBoundingClientRect(); return { left: w.left, right: w.right, bottom: w.bottom, vw: innerWidth, vh: innerHeight }; })()`);
      assert.ok(at.left >= 0 && at.right <= at.vw && at.bottom <= at.vh, `the reason is on the screen: ${J(at)}`);

      // Escape changes nothing: still marked, still named.
      await page.type("!");
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-fsheet") && ${NOTICE} !== null`);
      assert.equal((await page.run(FIELD("applicant.name"))).shown, "東京 Trading");

      await open("name");
      await retype(page, "Tokyo Trading");
      await page.run(WATCH_NOTICES);
      await done();
      await page.until(`!${FIELD("applicant.name")}.invalid && ${FIELD("applicant.name")}.shown === "Tokyo Trading"`);
      assert.equal(await page.run(NOTICE), null);
      assert.deepEqual(await page.run(`window.__notices`), [], "the old notice never comes back while the engine answers");
      await open("name");
      assert.equal(await page.run(why), null);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

describe("Revert under a finger (a phone)", { skip: RUN }, () => {
  test("the notice is two lines with its buttons beside them; the sheet's Revert puts the saved value back, the keys staying up", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(390, 844, true);
      await openEditor(page, { placement: "mobile", theme: "light", fileUrl: "/f/form.pdf" });
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      const open = async () => {
        await page.click(await centerOf(page, '.pdfe-overlay [data-field="applicant.name"]'));
        await page.until(`${SHEET}?.name === "Name" && ${SHEET}.focused`);
      };
      const done = async () => {
        await page.click(await centerOf(page, ".pdfe-fsheet-done"));
        await page.until(`!document.querySelector(".pdfe-fsheet") && !document.querySelector(".pdfe-bar[data-busy]")`);
      };
      const BOX = `const b = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, w: r.width, h: r.height }; };`;
      await open();
      await page.type("Ada");
      await done();
      await page.until(`${FIELD("applicant.name")}.shown === "Ada"`);
      const ground = `getComputedStyle(document.querySelector('.pdfe-overlay [data-field="applicant.name"]')).backgroundColor`;
      assert.equal(await page.run(ground), "rgb(237, 243, 255)", "filled, the sheet away: the tint of every filled field");
      await open();
      await retype(page, "東京 Trading");
      await done();
      await page.until(`${FIELD("applicant.name")}.invalid && ${NOTICE} !== null`);
      assert.equal(await page.run(ground), "rgb(237, 243, 255)", "refused, too");

      const line = await page.run(`(() => { ${BOX} return { line: b(".pdfe-said"), words: b(".pdfe-said-t"), revert: b(".pdfe-said .dlv-btn"), dismiss: b('.pdfe-said [aria-label="Dismiss"]') }; })()`);
      assert.ok(line.line.h <= 48, `compact: ${J(line)}`);
      assert.equal(line.words.h, 40, "what, then why");
      assert.ok(line.words.right <= line.revert.left && line.revert.right <= line.dismiss.left && line.dismiss.right <= line.line.right, J(line));
      assert.ok([line.revert, line.dismiss].every((r) => r.w >= 44 && r.h >= 44 && r.top >= line.line.top && r.bottom <= line.line.bottom), `a finger's 44, inside the line: ${J(line)}`);

      // The sheet: Revert on the reason's line, its face ending where Done's does.
      await open();
      const sheet = await page.run(`(() => { ${BOX} return { why: b(".pdfe-fsheet-why"), revert: b(".pdfe-fsheet .pdfe-do"), done: b(".pdfe-fsheet-done"), sheet: b(".pdfe-fsheet") }; })()`);
      assert.ok(sheet.revert.h >= 44 && sheet.revert.w >= 44 && sheet.revert.top >= sheet.done.bottom && sheet.revert.bottom <= sheet.sheet.bottom, J(sheet));
      assert.ok(near(sheet.revert.right - 6, sheet.done.right) && sheet.why.right <= sheet.revert.left, J(sheet));
      await page.type("!");
      await page.run(`(() => { window.__left = 0; document.querySelector("[data-fsheet-input]").addEventListener("blur", () => window.__left++); return true; })()`);
      await page.click(await centerOf(page, ".pdfe-fsheet .pdfe-do"));
      await page.until(`!document.querySelector(".pdfe-fsheet-why")`);
      const after = await page.run(SHEET);
      assert.deepEqual([after.name, after.value, after.focused], ["Name", "Ada", true]);
      assert.equal(await page.run(`window.__left`), 0, "the keys never went down");
      await done();
      await new Promise((r) => setTimeout(r, 400));
      assert.deepEqual(await page.run(FIELD("applicant.name")), { shown: "Ada", invalid: false, title: "" });
      assert.equal(await page.run(NOTICE), null);
      assert.deepEqual(page.said, []);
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
const settled = (page) => page.until(`document.getAnimations().every((a) => a.playState !== "running")`).then(() => new Promise((r) => setTimeout(r, 200)));

describe("Iter 3A pictures", { skip: (!SHOTS && "PDF_SHOTS_DIR is not set") || RUN }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices`, async () => {
      mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of MODES) {
            const base = `${d.name}-${m.name}`;
            await page.size(d.width, d.height, d.coarse);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; true`);
            await openEditor(page, { placement: d.placement, theme: m.theme, fileUrl: "/f/form.pdf" });
            // (a) The form: under a finger the name's sheet up with words in it; with a mouse the name typed in place.
            await chooseTool(page, "Fill form");
            await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
            const g = await page.run(FIELD_GEO);
            await page.click({ x: Math.round(g.agree.cx), y: Math.round(g.agree.cy) });
            await page.click({ x: Math.round(g.name.cx), y: Math.round(g.name.cy) });
            await page.until(coarse ? `document.activeElement?.matches("[data-fsheet-input]")` : `document.activeElement?.dataset.field === "applicant.name"`);
            await page.type("Ada Lovelace");
            await settled(page);
            assert.equal(await page.run(`document.activeElement.value`), "Ada Lovelace", `${base}: the words typed stay in the field`);
            await page.shot(join(SHOTS, `${base}-a-form.png`));
            const sheetTargets = coarse ? await page.run(`[...document.querySelectorAll(".pdfe-fsheet button")].map((b) => b.getBoundingClientRect()).filter((r) => r.height < 43.5 || r.width < 43.5).length`) : 0;
            if (coarse) await page.click(await centerOf(page, ".pdfe-fsheet-done"));
            else await page.key("Enter");
            const field = await page.run(FIELD_GEO);
            // (b) Ink: a marker's stroke over the words and a solid one under them.
            await chooseTool(page, "Draw", "Pen");
            await page.run(`window.__btn("Marker").click()`);
            const zig = async (y, n) => {
              const pts = [];
              for (let i = 0; i <= n; i++) pts.push(await pagePoint(page, 0.12 + (i * 0.7) / n, y + (i % 2 ? 0.025 : 0)));
              await page.drag(pts);
            };
            await zig(0.06, 10);
            await page.run(`window.__btn("Solid").click()`);
            await zig(0.36, 14);
            await page.until(`document.querySelectorAll('.pdfe-objs g[data-kind="ink"]').length === 2`);
            await settled(page);
            await page.shot(join(SHOTS, `${base}-b-ink.png`));
            // (c) Redact: an area over the title, previewed solid black.
            await chooseTool(page, "Redact");
            await page.drag([await pagePoint(page, 0.1, 0.045), await pagePoint(page, 0.5, 0.075)]);
            await page.until(`!window.__btn("Preview")?.disabled`);
            await page.run(`window.__btn("Preview").click()`);
            await settled(page);
            await page.shot(join(SHOTS, `${base}-c-redact.png`));
            const bar = await page.run(`(() => {
              const doc = document.scrollingElement;
              const small = matchMedia("(pointer: coarse)").matches ? [...document.querySelectorAll(".pdfe-bar button")].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== "hidden").map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 43.5 || r.width < 43.5)).length : 0;
              return { overflow: Math.max(0, Math.round(doc.scrollWidth - doc.clientWidth)), smallTargets: small };
            })()`);
            // (d) The rail's Outline (a phone has no room for the rail).
            let railTargets = 0;
            if (await page.run(`!!document.querySelector(".pdfe-rail-toggle")`)) {
              await page.click(await centerOf(page, ".pdfe-rail-toggle"));
              await page.until(`!!document.querySelector(".pdfe-rail-tabs")`);
              await page.click(await centerOf(page, '.pdfe-rail-tab[data-tab="outline"]'));
              await page.until(`!document.querySelector(".pdfe-outline").hidden`);
              await settled(page);
              await page.shot(join(SHOTS, `${base}-d-outline.png`));
              railTargets = coarse ? await page.run(`[...document.querySelectorAll(".pdfe-rail-tab, .pdfe-outline-go")].map((b) => b.getBoundingClientRect()).filter((r) => r.height < 43.5).length`) : 0;
            }
            found.push({ view: base, ...bar, sheetTargets, railTargets, nameH: field.name.h, nameExpect: 12 * field.k, agreeH: field.agree.ih, agreeExpect: 10 * field.k });
            await page.run(`window.__m.dispose(); true`);
          }
        }
      } finally {
        writeFileSync(join(SHOTS, `manifest-3a-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      for (const f of found) {
        assert.equal(f.overflow, 0, `${f.view}: horizontal overflow`);
        assert.equal(f.smallTargets, 0, `${f.view}: bar targets under 44px`);
        assert.equal(f.sheetTargets, 0, `${f.view}: sheet targets under 44px`);
        assert.equal(f.railTargets, 0, `${f.view}: rail targets under 44px`);
        assert.ok(near(f.nameH, f.nameExpect) && near(f.agreeH, f.agreeExpect), `${f.view}: fields are their document's boxes (${J(f)})`);
      }
    });
  }
});
