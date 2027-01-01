// Wave 5B · Presentations Insert image: the owner's sign-off pictures, taken in the running app (its shell, its routes,
// a real hub), never a mock-up, and checked as they are taken. A deck made with the real engine (the prebuilt
// pill-office-wasm), opened as a deliverable on a desktop (1440×900, a mouse), a tablet upright (834×1194) and a phone
// (390×844), under a finger on both, Dark and Light:
//
//   - `insert-menu` (Desktop): Insert › Image… open in the menu bar, beside Text box and Shape; the bar's Insert image
//     tool in view, the bar unscrolled.
//   - `image` (every surface): a real 1200 × 640 PNG chart through the file picker (Insert › Image… under a mouse, the
//     bar's Insert image under a finger): drawn in the slide's picture at once, centred, its proportions kept, picked
//     with its 8 handles and Format options; on the desktop the bar still fits unscrolled with it picked. One Undo
//     (Ctrl+Z) takes it away whole.
//   - `photo-upright` (Phone Dark and Light, Desktop Dark): a phone's portrait photo, stored as landscape pixels
//     (600 × 300) and EXIF Orientation 6, as a camera writes it: inserted upright (taller than wide, in its box and in
//     the pixels the slide draws), never on its side.
//   - Desktop Dark: a file past 10 MB and a file that is no picture: refused, said in the person's words, nothing added.
//   - Review 1 M1–M2 (every surface): `photo-24mp`, a 24 MP camera portrait (5712 × 4284 stored, Orientation 6) with
//     the canvas capped as iPhone and iPad cap it (no context past 16,777,216 px): inserted upright, drawn smaller to
//     fit (3547 × 4729), its top where the camera's was, no canvas ever asked past the cap. `notice-sideways`, a photo
//     the browser cannot turn upright (no `createImageBitmap`): inserted as it came, and said. `notice-unreadable`, a
//     file that will not read once picked: said, nothing added, no unhandled rejection, Insert image on again.
//
// Measured beside each (`slides-track5b-facts.json`): no console error or uncaught fault, no sideways page scroll, no
// Steer bar. Exits 1 on any fault.
//
//   CHROME=… node test/slides-track5b-shots.mjs <folder>        (the release pill-hub and the app built first)

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { openApp, saidSince } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "slides-track5b-shots");
mkdirSync(out, { recursive: true });
const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const MAIN = "section.dlv:not([data-placement=inline])";
const Q = (s) => J(`${MAIN} ${s}`);
const CTRL = 2;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const PHOTO_ON = (device, theme) => device.name === "phone" || (device.name === "desktop" && theme === "dark");

/** A 1200 × 640 PNG of a quiet bar chart (paper ground, ink bars): a picture someone would put on a slide. */
function chartPng(w = 1200, h = 640) {
  const row = w * 3 + 1;
  const raw = Buffer.alloc(row * h);
  const bars = [0.42, 0.66, 0.51, 0.83, 0.72, 0.9];
  const ink = [[58, 109, 184], [17, 85, 204], [58, 109, 184], [17, 85, 204], [58, 109, 184], [17, 85, 204]];
  for (let y = 0; y < h; y++) {
    raw[y * row] = 0;
    for (let x = 0; x < w; x++) {
      let c = [246, 244, 238];
      if (y === h - 80 || (y > 60 && y < h - 80 && (h - 80 - y) % 100 === 0)) c = [214, 210, 200];
      const slot = Math.floor((x - 120) / 170);
      const inBar = slot >= 0 && slot < bars.length && (x - 120) % 170 < 110;
      if (inBar && y < h - 80 && y > h - 80 - bars[slot] * (h - 160)) c = ink[slot];
      raw.set(c, y * row + 1 + x * 3);
    }
  }
  const chunk = (type, data) => {
    const b = Buffer.alloc(12 + data.length);
    b.writeUInt32BE(data.length, 0);
    b.write(type, 4, "latin1");
    data.copy(b, 8);
    b.writeUInt32BE(crc32(b.subarray(4, 8 + data.length)), 8 + data.length);
    return b;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

/** The deck: a title slide ("Quarterly review", a line under it) and a second one, made with the engine's own ops. */
async function deck() {
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const apply = (b, ops) => glue.apply_operations(b, J(ops));
  let b = glue.create_blank("pptx");
  const title = glue.inspect_document(b).deck.slides[0].shapes.find((x) => x.has_text_frame);
  b = apply(b, [
    { op: "pptx_replace_shape_text", slide_index: 0, shape: { index: title.shape_index }, new_text: "Quarterly review" },
    { op: "pptx_add_text_box", slide_index: 0, x: 914_400, y: 5_486_400, cx: 6_400_800, cy: 685_800, text: "Revenue up 18% on the quarter" },
    { op: "pptx_duplicate_slide", slide_index: 0 },
    { op: "pptx_replace_shape_text", slide_index: 1, shape: { index: title.shape_index }, new_text: "Where we stand" },
  ]);
  return Buffer.from(b);
}

const app = await openApp({ width: 1440, height: 900, listen: true });
const facts = [];
const faults = [];
const fault = (s) => {
  faults.push(s);
  console.log(`FAULT ${s}`);
};
try {
  const bytes = await deck();
  const pngPath = join(out, "q3-chart.png.src");
  writeFileSync(pngPath, chartPng());
  // Refusals: past 10 MiB (a PNG's own signature, so only its size is wrong), and words saved as .png.
  const bigPath = join(out, "too-big.png.src");
  const big = Buffer.alloc(10 * 1024 * 1024 + 1);
  chartPng(8, 8).copy(big, 0);
  writeFileSync(bigPath, big);
  const notPath = join(out, "notes.png.src");
  writeFileSync(notPath, "These are meeting notes, saved with the wrong ending.\n");
  let photoPath = null;
  let bigPhotoPath = null;

  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Slides 5B ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;

  const until = (expr, ms = 15_000) => app.until(expr, ms);
  const ok = (p) => p.then(
    () => true,
    () => false,
  );
  const key = (k, code, vk, modifiers = 0) =>
    app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  /** `sel`: a selector as JSON (`Q(…)`), or `{ el: "<an expression giving the element>" }`. */
  const center = (sel) => app.run(`(() => { const e = ${typeof sel === "string" ? `document.querySelector(${sel})` : sel.el}; if (!e) return null; e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
  const click = async (sel) => {
    const c = await center(sel);
    if (!c) throw new Error(`${J(sel)} is not on screen`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
  };
  const tap = async (sel) => {
    const c = await center(sel);
    if (!c) throw new Error(`${J(sel)} is not on screen`);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: c.x, y: c.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
  /** What the page threw or logged as an error since the last look (the network's own lines left out). */
  let since = () => app.said;
  const newErrors = () => {
    const fresh = since().filter((m) => m.level === "error" && !String(m.text).startsWith("[network]"));
    since = saidSince(app.said);
    return fresh.map((m) => String(m.text).slice(0, 300));
  };
  const page = (extra) =>
    app.run(`(() => {
      const steer = [...document.querySelectorAll(".dlv-steer, [class*=steer-bar], [data-steer]")].filter((e) => e.getClientRects().length > 0).length;
      return { coarse: matchMedia("(pointer: coarse)").matches, steer, overflowX: document.documentElement.scrollWidth > innerWidth + 1, ...${extra} };
    })()`);
  const shot = async (name, said) => {
    await settled();
    await sleep(250);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    const errors = newErrors();
    facts.push({ name, ...said, errors });
    console.log(`SHOT ${name} ${J(said)}`);
  };
  const note = (name, said) => facts.push({ name, ...said, errors: newErrors() });
  /** Opens a file afresh (away from any first: the shared surface would take the same one up again). */
  const open = async (id) => {
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await until(`!document.querySelector(${J(MAIN)})`).catch(() => {});
    await sleep(500);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
    await until(`!!document.querySelector(${Q(".dlv-office-deck .dlv-od-pick img")}) && document.querySelectorAll(${Q(".dlv-od-hit")}).length >= 2 && !!document.querySelector(${Q(".dlv-sp-imagetool")})`, 45_000);
    await sleep(500);
  };
  /** The bar as it rests: does it fit unscrolled, is Insert image whole in it, and is it on. */
  const bar = () =>
    app.run(`(() => {
      const row = document.querySelector(${Q(".dlv-sp-toolbar")});
      const t = row.querySelector(".dlv-sp-imagetool");
      const a = t.getBoundingClientRect(), b = row.getBoundingClientRect();
      return {
        fits: row.scrollWidth <= row.clientWidth + 1, scrollLeft: Math.round(row.scrollLeft), barWidth: row.clientWidth, barScroll: row.scrollWidth,
        tool: { shown: a.width > 0 && a.left >= b.left - 0.5 && a.right <= b.right + 0.5, disabled: t.disabled, label: t.getAttribute("aria-label"), w: Math.round(a.width), h: Math.round(a.height), radius: getComputedStyle(t).borderRadius, after: t.previousElementSibling?.getAttribute("aria-label") ?? null },
      };
    })()`);
  const pictures = () => app.run(`document.querySelectorAll(${Q('.dlv-od-hit[data-kind="picture"]')}).length`);
  /** The picture picked: its box against the slide's, its handles, the panel, and what the slide's own drawing holds. */
  const picked = () =>
    app.run(`(async () => {
      const h = document.querySelector(${Q('.dlv-od-hit[data-kind="picture"].is-selected')});
      const slide = document.querySelector(${Q(".dlv-od-pick img")});
      if (!h || !slide) return { picked: false };
      const r = h.getBoundingClientRect(), s = slide.getBoundingClientRect();
      const svg = atob((slide.getAttribute("src") ?? "").split(",")[1] ?? "");
      const hrefs = [...svg.matchAll(/<image[^>]*?(?:xlink:)?href="(data:image\\/[a-z]+;base64,[^"]+)"/g)].map((m) => m[1]);
      const sizes = await Promise.all(hrefs.map((u) => new Promise((res) => { const i = new Image(); i.onload = () => res([i.naturalWidth, i.naturalHeight]); i.onerror = () => res(null); i.src = u; })));
      const handles = [...document.querySelectorAll(${Q(".dlv-od-sel:not(.is-member) .dlv-od-handle")})].filter((e) => e.getClientRects().length > 0 && getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden").length;
      const panel = document.querySelector(${Q('.dlv-od-panel[aria-label="Format options"]')});
      return {
        picked: true,
        box: [Math.round(r.width), Math.round(r.height)],
        ratio: Math.round((r.width / r.height) * 1000) / 1000,
        gaps: { left: Math.round(r.left - s.left), right: Math.round(s.right - r.right), top: Math.round(r.top - s.top), bottom: Math.round(s.bottom - r.bottom) },
        handles,
        focused: document.activeElement === h,
        panel: !!panel && panel.getClientRects().length > 0,
        drawn: sizes.filter(Boolean),
      };
    })()`);
  const stubPicker = () => app.run(`(() => { if (window.__stubbed) return true; window.__stubbed = true; const orig = HTMLInputElement.prototype.click; HTMLInputElement.prototype.click = function () { if (this.classList.contains("dlv-sp-imagefile")) { window.__picked = (window.__picked ?? 0) + 1; return; } return orig.call(this); }; return true; })()`);
  /** Insert image as a person reaches it: Insert › Image… in the menu bar under a mouse, the bar's tool under a finger. */
  const pickImage = async (device) => {
    await app.run(`(window.__picked = 0, true)`);
    if (device.touch) await tap(Q(".dlv-sp-toolbar .dlv-sp-imagetool"));
    else {
      await click({ el: `[...document.querySelectorAll(${Q(".dlv-sp-menubar .dlv-sp-menu-t")})].find((m) => m.textContent.trim() === "Insert")` });
      await until(`[...document.querySelectorAll('[role=menu][aria-label="Insert"] [role=menuitem]')].some((m) => m.textContent.trim() === "Image…")`, 5_000);
      await click({ el: `[...document.querySelectorAll('[role=menu][aria-label="Insert"] [role=menuitem]')].find((m) => m.textContent.trim() === "Image…")` });
    }
    return ok(until(`window.__picked === 1`, 5_000));
  };
  const give = async (path) => {
    const { root } = await app.send("DOM.getDocument", { depth: 0 });
    const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: `${MAIN} .dlv-sp-imagefile` });
    await app.send("DOM.setFileInputFiles", { nodeId, files: [path] });
  };
  const restPointer = (device) => (device.touch ? Promise.resolve() : app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: device.height - 4, button: "none", buttons: 0 }));
  /** Ctrl+Z on the deck (the picked picture holds the keys); the toolbar's Undo where the keys did not reach. */
  const undoOnce = async (count) => {
    await key("z", "KeyZ", 90, CTRL);
    if (await ok(until(`document.querySelectorAll(${Q('.dlv-od-hit[data-kind="picture"]')}).length === ${count}`, 8_000))) return "keys";
    const undo = `[...document.querySelectorAll('${MAIN} button[aria-label="Undo"]')].find((b) => b.getClientRects().length > 0 && !b.disabled)`;
    await app.run(`((${undo})?.click(), true)`);
    return (await ok(until(`document.querySelectorAll(${Q('.dlv-od-hit[data-kind="picture"]')}).length === ${count}`, 8_000))) ? "button" : null;
  };
  const say = (words) => ok(until(`document.body.innerText.includes(${J(words)})`, 8_000));

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      const tag = `slides-5b-${device.name}-${theme}`;
      const id = registerKept(app.hub, { project, thread, name: `Quarterly Review (${device.name} ${theme}).pptx`, mime: PPTX, bytes });
      await open(id);
      await stubPicker();
      // What the reload and the open said is kept beside the pictures, never counted against this change.
      facts.push({ name: `${tag}-open`, openErrors: newErrors() });

      // (1) The bar at rest, nothing picked: Insert image on, in the Tools beside Shape; on a desktop, all of it unscrolled.
      const rest = await page(`${J(await bar())}`);
      if (rest.tool.disabled) fault(`${tag}: Insert image off on an editable deck`);
      if (rest.tool.after !== "Shape") fault(`${tag}: Insert image is not beside Shape (${rest.tool.after})`);
      if (device.touch && (rest.tool.w < 44 || rest.tool.h < 44)) fault(`${tag}: Insert image under 44px on a finger (${rest.tool.w}×${rest.tool.h})`);
      if (!device.touch && (!rest.fits || rest.scrollLeft !== 0 || !rest.tool.shown)) fault(`${tag}: the bar does not fit unscrolled with nothing picked (${J(rest)})`);

      // (2) Desktop: Insert › Image… open in the menu bar.
      if (device.name === "desktop") {
        await click({ el: `[...document.querySelectorAll(${Q(".dlv-sp-menubar .dlv-sp-menu-t")})].find((m) => m.textContent.trim() === "Insert")` });
        await until(`!!document.querySelector('[role=menu][aria-label="Insert"]')`, 5_000).catch(() => fault(`${tag}: Insert menu did not open`));
        const menu = await app.run(`(() => { const m = document.querySelector('[role=menu][aria-label="Insert"]'); return m ? [...m.querySelectorAll("[role=menuitem]")].map((i) => ({ text: i.textContent.trim(), disabled: i.hasAttribute("data-disabled") || i.getAttribute("aria-disabled") === "true" })) : null; })()`);
        const item = menu?.find((m) => m.text === "Image…");
        await shot(`${tag}-insert-menu`, { ...rest, menu });
        if (!item || item.disabled) fault(`${tag}: Insert › Image… not offered (${J(menu)})`);
        if (menu && menu.map((m) => m.text).indexOf("Image…") !== menu.length - 1) fault(`${tag}: Image… is not after Text box and Shape (${J(menu)})`);
        await key("Escape", "Escape", 27);
        await until(`!document.querySelector('[role=menu][aria-label="Insert"]')`, 5_000).catch(() => {});
        await restPointer(device);
      }

      // (3) The chart through the picker: drawn, centred, proportions kept, picked with its handles.
      const opened = await pickImage(device);
      if (!opened) fault(`${tag}: Insert image opened no picker`);
      await give(pngPath);
      const inserted = await ok(until(`!!document.querySelector(${Q('.dlv-od-hit[data-kind="picture"].is-selected')})`, 30_000));
      if (!inserted) fault(`${tag}: the chart is not on the slide, picked`);
      await sleep(400);
      await restPointer(device);
      const pic = await picked();
      const barPicked = await bar();
      const imageFacts = await page(`${J({ ...pic, bar: barPicked, count: await pictures() })}`);
      await shot(`${tag}-image`, imageFacts);
      if (pic.picked) {
        if (Math.abs(pic.ratio - 1200 / 640) > 0.03) fault(`${tag}: the chart's proportions changed (${pic.ratio})`);
        if (Math.abs(pic.gaps.left - pic.gaps.right) > 2 || Math.abs(pic.gaps.top - pic.gaps.bottom) > 2) fault(`${tag}: the chart is not centred (${J(pic.gaps)})`);
        if (pic.handles !== 8) fault(`${tag}: ${pic.handles} handles on the picked picture`);
        if (!pic.panel && device.name === "desktop") fault(`${tag}: no Format options beside the picked picture`);
        if (!pic.drawn.some(([w, h]) => w === 1200 && h === 640)) fault(`${tag}: the slide's drawing holds no 1200 × 640 picture (${J(pic.drawn)})`);
      }
      if (imageFacts.count !== 1) fault(`${tag}: ${imageFacts.count} pictures after one insert`);
      if (!device.touch && (!barPicked.fits || barPicked.scrollLeft !== 0)) fault(`${tag}: the bar does not fit unscrolled with the picture picked (${J(barPicked)})`);

      // (4) One Undo takes it away whole.
      const how = await undoOnce(0);
      note(`${tag}-image-undo`, { undone: !!how, how });
      if (!how) fault(`${tag}: one Undo does not take the picture away`);

      // (5) The sideways phone photo, made upright.
      if (PHOTO_ON(device, theme)) {
        if (!photoPath) {
          const b64 = await app.run(`(async () => {
            const c = document.createElement("canvas"); c.width = 600; c.height = 300;
            const g = c.getContext("2d");
            g.fillStyle = "#1155CC"; g.fillRect(0, 0, 300, 300);
            g.fillStyle = "#F6F4EE"; g.fillRect(300, 0, 300, 300);
            g.fillStyle = "#3A6DB8"; g.fillRect(320, 20, 260, 120);
            const raw = new Uint8Array(await (await new Promise((r) => c.toBlob(r, "image/jpeg", 0.9))).arrayBuffer());
            // APP1 Exif, big-endian TIFF, one IFD0 entry: Orientation (0x0112) SHORT 6.
            const exif = [0xff, 0xe1, 0x00, 0x22, 0x45, 0x78, 0x69, 0x66, 0x00, 0x00, 0x4d, 0x4d, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
            const out = new Uint8Array(raw.length + exif.length);
            out.set(raw.subarray(0, 2), 0); out.set(exif, 2); out.set(raw.subarray(2), 2 + exif.length);
            let s = ""; for (const x of out) s += String.fromCharCode(x); return btoa(s);
          })()`);
          photoPath = join(out, "portrait-o6.jpg.src");
          writeFileSync(photoPath, Buffer.from(b64, "base64"));
        }
        if (!(await pickImage(device))) fault(`${tag}: Insert image opened no picker (photo)`);
        await give(photoPath);
        if (!(await ok(until(`!!document.querySelector(${Q('.dlv-od-hit[data-kind="picture"].is-selected')})`, 30_000)))) fault(`${tag}: the photo is not on the slide, picked`);
        await sleep(400);
        await restPointer(device);
        const photo = await picked();
        await shot(`${tag}-photo-upright`, await page(`${J(photo)}`));
        if (photo.picked) {
          if (!(photo.box[1] > photo.box[0])) fault(`${tag}: the photo's box is not upright (${J(photo.box)})`);
          if (Math.abs(photo.ratio - 0.5) > 0.03) fault(`${tag}: the photo is out of proportion (${photo.ratio})`);
          if (!photo.drawn.some(([w, h]) => w === 300 && h === 600)) fault(`${tag}: the slide does not draw upright 300 × 600 pixels (${J(photo.drawn)})`);
        }
        if (!(await undoOnce(0))) fault(`${tag}: one Undo does not take the photo away`);
      }

      // (6) Desktop Dark: what the engine would refuse, refused here first, in the person's words.
      if (device.name === "desktop" && theme === "dark") {
        for (const [path, words] of [
          [bigPath, "Pick an image under 10 MB"],
          [notPath, "Pick a PNG, JPEG or GIF"],
        ]) {
          if (!(await pickImage(device))) fault(`${tag}: Insert image opened no picker (${words})`);
          await give(path);
          const said = await say(words);
          await sleep(300);
          const count = await pictures();
          const free = await app.run(`!document.querySelector(${Q(".dlv-sp-imagetool")}).disabled`);
          note(`${tag}-refused-${words.includes("MB") ? "big" : "kind"}`, { said, count, free });
          if (!said) fault(`${tag}: "${words}" not said`);
          if (count !== 0) fault(`${tag}: a refused file added ${count} pictures`);
          if (!free) fault(`${tag}: Insert image stays off after a refusal`);
        }
      }

      // (7) Review 1 M2: a 24 MP camera portrait where the canvas is capped as on iPhone and iPad.
      if (!bigPhotoPath) {
        const b64 = await app.run(`(async () => {
          const c = document.createElement("canvas"); c.width = 5712; c.height = 4284;
          const g = c.getContext("2d");
          // Stored as the camera holds it: its top (blue) on the left, to be turned a quarter clockwise.
          g.fillStyle = "#1155CC"; g.fillRect(0, 0, 1428, 4284);
          g.fillStyle = "#F6F4EE"; g.fillRect(1428, 0, 4284, 4284);
          g.fillStyle = "#3A6DB8"; g.fillRect(2200, 600, 2800, 1400);
          const raw = new Uint8Array(await (await new Promise((r) => c.toBlob(r, "image/jpeg", 0.85))).arrayBuffer());
          const exif = [0xff, 0xe1, 0x00, 0x22, 0x45, 0x78, 0x69, 0x66, 0x00, 0x00, 0x4d, 0x4d, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
          const out = new Uint8Array(raw.length + exif.length);
          out.set(raw.subarray(0, 2), 0); out.set(exif, 2); out.set(raw.subarray(2), 2 + exif.length);
          let s = ""; for (let i = 0; i < out.length; i += 0x8000) s += String.fromCharCode(...out.subarray(i, i + 0x8000)); return btoa(s);
        })()`);
        bigPhotoPath = join(out, "camera-24mp-o6.jpg.src");
        writeFileSync(bigPhotoPath, Buffer.from(b64, "base64"));
      }
      // WebKit's cap stood in for: a canvas past 16,777,216 px gives no context; the largest asked for is kept.
      await app.run(`(() => {
        if (window.__capped) return true; window.__capped = true; window.__canvasMost = 0;
        const cap = (proto) => { const get = proto.getContext; proto.getContext = function (...a) { const n = this.width * this.height; window.__canvasMost = Math.max(window.__canvasMost, n); return n > 16777216 ? null : get.apply(this, a); }; };
        cap(HTMLCanvasElement.prototype); if (typeof OffscreenCanvas !== "undefined") cap(OffscreenCanvas.prototype);
        return true;
      })()`);
      if (!(await pickImage(device))) fault(`${tag}: Insert image opened no picker (24 MP photo)`);
      await give(bigPhotoPath);
      if (!(await ok(until(`!!document.querySelector(${Q('.dlv-od-hit[data-kind="picture"].is-selected')})`, 45_000)))) fault(`${tag}: the 24 MP photo is not on the slide, picked`);
      await sleep(400);
      await restPointer(device);
      const big = await picked();
      // Its top: the drawn picture's top band blue (the camera's top), its bottom band paper.
      const bands = await app.run(`(async () => {
        const slide = document.querySelector(${Q(".dlv-od-pick img")});
        const svg = atob((slide?.getAttribute("src") ?? "").split(",")[1] ?? "");
        const urls = [...svg.matchAll(/<image[^>]*?(?:xlink:)?href="(data:image\\/[a-z]+;base64,[^"]+)"/g)].map((m) => m[1]);
        for (const u of urls) {
          const i = new Image(); i.src = u; await i.decode().catch(() => {});
          if (i.naturalWidth < 1000) continue;
          const c = document.createElement("canvas"); c.width = 40; c.height = 40;
          const g = c.getContext("2d"); g.drawImage(i, 0, 0, 40, 40);
          const px = (x, y) => [...g.getImageData(x, y, 1, 1).data.slice(0, 3)];
          return { top: px(20, 2), bottom: px(20, 37), canvasMost: window.__canvasMost };
        }
        return { top: null, bottom: null, canvasMost: window.__canvasMost };
      })()`);
      await shot(`${tag}-photo-24mp`, await page(`${J({ ...big, ...bands })}`));
      if (big.picked) {
        if (!(big.box[1] > big.box[0])) fault(`${tag}: the 24 MP photo's box is not upright (${J(big.box)})`);
        if (Math.abs(big.ratio - 0.75) > 0.03) fault(`${tag}: the 24 MP photo is out of proportion (${big.ratio})`);
        if (!big.drawn.some(([w, h]) => w === 3547 && h === 4729)) fault(`${tag}: the slide does not draw the photo upright at 3547 × 4729 (${J(big.drawn)})`);
      }
      const blue = (p) => !!p && p[2] > 150 && p[0] < 80;
      if (!blue(bands.top) || blue(bands.bottom)) fault(`${tag}: the 24 MP photo's top is not where the camera's was (${J(bands)})`);
      if (!(bands.canvasMost > 0 && bands.canvasMost <= 16_777_216)) fault(`${tag}: a canvas was asked past iOS's cap (${bands.canvasMost})`);
      if (!(await undoOnce(0))) fault(`${tag}: one Undo does not take the 24 MP photo away`);

      // (8) Review 1 M1 + Track 5A Review 2 M1: a photo the browser cannot straighten goes in as it came, and is said.
      if (photoPath) {
        await app.run(`(window.__cib = window.createImageBitmap, window.createImageBitmap = undefined, true)`);
        if (!(await pickImage(device))) fault(`${tag}: Insert image opened no picker (sideways)`);
        await give(photoPath);
        const said = await say("Couldn't turn this photo upright");
        await ok(until(`!!document.querySelector(${Q('.dlv-od-hit[data-kind="picture"].is-selected')})`, 15_000));
        await sleep(300);
        await restPointer(device);
        await app.run(`(window.createImageBitmap = window.__cib, true)`);
        const count = await pictures();
        await shot(`${tag}-notice-sideways`, await page(`${J({ said, count })}`));
        if (!said) fault(`${tag}: the sideways fallback is not said`);
        if (count !== 1) fault(`${tag}: ${count} pictures after a sideways insert`);
        if (!(await undoOnce(0))) fault(`${tag}: one Undo does not take the sideways photo away`);
      }

      // (9) Review 1 M1: a file that will not read once picked (moved, gone): said, nothing added, never unhandled.
      await app.run(`(() => { const read = File.prototype.arrayBuffer; File.prototype.arrayBuffer = function () { File.prototype.arrayBuffer = read; return Promise.reject(new DOMException("The file could not be read", "NotReadableError")); }; return true; })()`);
      if (!(await pickImage(device))) fault(`${tag}: Insert image opened no picker (unreadable)`);
      await give(pngPath);
      const unread = await say("Couldn't read that file. Pick it again.");
      await sleep(300);
      await restPointer(device);
      const unreadFacts = { said: unread, count: await pictures(), free: await app.run(`!document.querySelector(${Q(".dlv-sp-imagetool")}).disabled`) };
      await shot(`${tag}-notice-unreadable`, await page(`${J(unreadFacts)}`));
      if (!unread) fault(`${tag}: an unreadable file is not said`);
      if (unreadFacts.count !== 0) fault(`${tag}: an unreadable file added ${unreadFacts.count} pictures`);
      if (!unreadFacts.free) fault(`${tag}: Insert image stays off after an unreadable file`);
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
  for (const f of facts) {
    if (f.overflowX) fault(`${f.name}: scrolls sideways`);
    if (f.steer) fault(`${f.name}: a Steer bar is drawn`);
    if (f.errors?.length) fault(`${f.name}: ${f.errors.length} console errors: ${J(f.errors)}`);
  }
} catch (e) {
  fault(String(e?.stack ?? e));
} finally {
  await app.close();
}
writeFileSync(join(out, "slides-track5b-facts.json"), J({ facts, faults }, null, 2));
console.log(`slides-track5b-shots: ${facts.length} facts, ${faults.length} faults`);
for (const f of faults) console.log(`FAULT ${f}`);
process.exit(faults.length ? 1 : 0);
