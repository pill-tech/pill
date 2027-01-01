// Slides UI follow-up (Track 3D-UI): pictures for the 4-layer gate's visual audit and the owner's sign-off, taken in the
// real app (the demo hub, the built client, the deck opened as a deliverable), with each picture's facts measured and
// held beside it (`manifest.json`). Two decks, made with the real engine (the prebuilt pill-office-wasm):
//
//   - "Regional Plan.pptx": every slide holds a table and an animation (kept, never editable here). New slide makes an
//     empty slide in its layout all the same (`pptx_add_slide`; no slide is copied).
//   - "Launch Review Deck.pptx": a date field ("Updated 12/20/2025") on the first two slides, and "2025" typed in the
//     words of two others. Find "2025" counts the typed ones only; Replace all goes in whole, the fields untouched.
//
// On each surface (Desktop 1440×900 with a mouse; Tablet 834×1194, Phone 390×844 and Phone on its side 932×430 under a
// finger), Dark and Light: the new slide made from the strip's +, Find with the fields passed by, and the Background
// menu with a swatch highlighted (its plate measured against the menu's ground). The facts held: no uncaught fault, no
// page overflow; the highlighted swatch's colour is not the menu's; the new slide's tile clear of New slide pinned at the
// strip's end, which across the top is opaque over the strip's height; on the phone on its side, the strip is a column
// and (at rest: no edit held, Find closed, its own picture) the slide at least 300px wide; upright, the strip runs across
// the top.
//
//   CHROME=… node test/slides-followup-shots.mjs <folder>        (the release pill-hub and the app built first)

import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, inflateRawSync } from "node:zlib";
import { openApp, saidSince } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "slides-followup-shots");
mkdirSync(out, { recursive: true });

// SHOTS_DEVICES=a,b: those surfaces alone. SHOTS_SOFT=1: a layout miss is said (and the run ends 1) rather than thrown,
// so every picture is still taken.
const ONLY = process.env.SHOTS_DEVICES ? process.env.SHOTS_DEVICES.split(",") : null;
const SOFT = process.env.SHOTS_SOFT === "1";
const misses = [];
const check = (ok, said) => {
  if (ok) return;
  if (!SOFT) assert.fail(said);
  misses.push(said);
  console.log(`MISS ${said}`);
};
const ALL_DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  { name: "phone-landscape", width: 932, height: 430, touch: true, mobile: true },
];
const DEVICES = ALL_DEVICES.filter((d) => !ONLY || ONLY.includes(d.name));
const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

// ------------------------------------------------------------------------------------------------- the decks

const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
const apply = (b, ops) => glue.apply_operations(b, J(ops));

/** Six slides of a launch review, as the showcase seeds it, with these words. */
function deck(slides) {
  let b = glue.create_blank("pptx");
  const shapes = glue.inspect_document(b).deck.slides[0].shapes.filter((x) => x.has_text_frame);
  const [title, sub] = [shapes[0]?.shape_index, shapes[1]?.shape_index];
  b = apply(b, Array.from({ length: slides.length - 1 }, (_, i) => ({ op: "pptx_duplicate_slide", slide_index: i })));
  const words = [];
  slides.forEach(([t, s], i) => {
    if (title !== undefined) words.push({ op: "pptx_replace_shape_text", slide_index: i, shape: { index: title }, new_text: t });
    if (sub !== undefined) words.push({ op: "pptx_replace_shape_text", slide_index: i, shape: { index: sub }, new_text: s });
  });
  return Buffer.from(apply(b, words));
}

/** Every part of a package, in its order. */
function parts(bytes) {
  const b = Buffer.from(bytes);
  let end = b.length - 22;
  while (end >= 0 && b.readUInt32LE(end) !== 0x06054b50) end--;
  const list = [];
  for (let k = 0, at = b.readUInt32LE(end + 16); k < b.readUInt16LE(end + 10); k++) {
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const name = b.subarray(at + 46, at + 46 + nameLen).toString("utf8");
    const from = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
    const raw = b.subarray(from, from + b.readUInt32LE(at + 20));
    list.push({ name, data: b.readUInt16LE(at + 10) === 8 ? inflateRawSync(raw) : Buffer.from(raw) });
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return list;
}
/** A package of these parts, stored. */
function zipStored(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const n = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0x21, 12);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(data.length, 18);
    lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(n.length, 26);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0x21, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(data.length, 20);
    ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(n.length, 28);
    ch.writeUInt32LE(offset, 42);
    locals.push(lh, n, data);
    centrals.push(ch, n);
    offset += 30 + n.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, eocd]);
}
/** Each slide part `pick` names, its XML changed by `edit`. */
const editSlides = (bytes, pick, edit) => zipStored(parts(bytes).map((p) => (/^ppt\/slides\/slide\d+\.xml$/.test(p.name) && pick(p.name) ? { name: p.name, data: Buffer.from(edit(p.data.toString("utf8")), "utf8") } : p)));

const cell = (t) => `<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1200"/><a:t>${t}</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>`;
const row = (...ts) => `<a:tr h="320040">${ts.map(cell).join("")}</a:tr>`;
/** A small table at the slide's lower right (a graphic frame: kept, never editable here). */
const TABLE_XML = `<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="95" name="Owners"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="7772400" y="5029200"/><a:ext cx="3657600" cy="960120"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1" bandRow="1"/><a:tblGrid><a:gridCol w="1828800"/><a:gridCol w="1828800"/></a:tblGrid>${row("Region", "Lead")}${row("Gulf", "Mariam")}${row("Maghreb", "Youssef")}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>`;
/** An animation on the slide: the capability map keeps the slide (`slide:N`). */
const TIMING_XML = '<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"/></p:par></p:tnLst></p:timing>';
/** "Updated 12/20/2025" at the slide's foot: the date is a field (`a:fld`), the word before it a run. */
const DATE_FIELD_XML = '<p:sp><p:nvSpPr><p:cNvPr id="60" name="Updated"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="6172200"/><a:ext cx="3657600" cy="369332"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="none"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1200"/><a:t>Updated </a:t></a:r><a:fld id="{6F2B1C7E-21DE-4FAA-801E-634DDDAF4B2C}" type="datetime1"><a:rPr lang="en-US" sz="1200"/><a:t>12/20/2025</a:t></a:fld></a:p></p:txBody></p:sp>';

const REGIONAL = editSlides(
  deck([
    ["Regional plan", "Q4, the Gulf first"],
    ["Where we stand", "Revenue up 18% on the quarter\nEight regions on one calendar"],
    ["Three steps", "Price: four plans, not eleven\nPartners: one in each new region"],
    ["What we ask", "Approve the Maghreb line\nOpen hiring in November"],
  ]),
  () => true,
  (x) => x.replace("</p:spTree>", `${TABLE_XML}</p:spTree>`).replace("</p:sld>", `${TIMING_XML}</p:sld>`),
);
const LAUNCH = editSlides(
  deck([
    ["Launch review", "Q4 2025, the Gulf first"],
    ["Where we stand", "Revenue up 18% on the quarter\nEight regions on one calendar\nCollections down to 71 days"],
    ["Three steps to launch", "Price: four plans, not eleven\nPartners: one in each new region\nPeople: seven roles from November"],
    ["What it costs", "Maghreb: 18,000 for 2025\nMoved from the Levant: 2,000\nContingency held at 5%"],
    ["What we ask", "Approve the Maghreb line\nMove 2,000 from the Levant\nOpen hiring in November"],
  ]),
  (name) => name === "ppt/slides/slide1.xml" || name === "ppt/slides/slide2.xml",
  (x) => x.replace("</p:spTree>", `${DATE_FIELD_XML}</p:spTree>`),
);
// The decks as the engine reads them: every slide of the first kept by the map; the second's dates are fields.
{
  const r = glue.inspect_document(REGIONAL);
  const locked = new Set(r.capabilities.features.filter((f) => f.level !== "editable").flatMap((f) => f.targets));
  assert.ok(
    r.deck.slides.every((s) => locked.has(`slide:${s.slide_index}`) && s.shapes.some((x) => x.kind === "graphic_frame")),
    "every slide of Regional Plan animated and holding a table",
  );
  assert.ok(r.capabilities.operations.includes("pptx_add_slide"), "the engine adds slides to it");
  const l = glue.inspect_document(LAUNCH);
  const spans = l.deck.slides.flatMap((s) => s.shapes.flatMap((x) => x.field_spans ?? []));
  assert.equal(spans.length, 2, `two date fields (${J(spans)})`);
}

// ------------------------------------------------------------------------------------------------- the app

const app = await openApp({ width: 1440, height: 900, listen: true });
const manifest = [];
const faults = [];
try {
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Slides follow-up ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
  const ids = {
    regional: registerKept(app.hub, { project, thread, name: "Regional Plan.pptx", mime: PPTX, bytes: REGIONAL }),
    launch: registerKept(app.hub, { project, thread, name: "Launch Review Deck.pptx", mime: PPTX, bytes: LAUNCH }),
  };
  const MAIN = "section.dlv:not([data-placement=inline])";
  const Q = (sel) => J(`${MAIN} ${sel}`);
  const until = (expr, ms = 15_000) => app.until(expr, ms);
  const mouse = (type, x, y) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
  const click = async (x, y) => {
    await mouse("mousePressed", x, y);
    await mouse("mouseReleased", x, y);
  };
  const key = (k, code, vk, modifiers = 0) =>
    app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const center = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ inline: "nearest", block: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
  const menuOpen = `[...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length > 0)`;
  const closeMenus = async () => {
    for (let i = 0; i < 3 && (await app.run(menuOpen)); i++) {
      await key("Escape", "Escape", 27);
      await sleep(250);
    }
  };
  const focusDeck = () => app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
  const slideCount = () => app.run(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length`);
  const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
  /** What the page threw or logged as an error since the last look (the network's own lines left out). */
  let since = () => app.said;
  const newFaults = () => {
    const fresh = since().filter((m) => m.level === "error" && !String(m.text).startsWith("[network]"));
    since = saidSince(app.said);
    return fresh.map((m) => String(m.text).slice(0, 300));
  };
  const open = async (id) => {
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await until(`!document.querySelector(${J(MAIN)})`).catch(() => {});
    await sleep(400);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
    await until(`!!document.querySelector(${Q(".dlv-office-deck .dlv-od-pick img")})`, 45_000);
    await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length >= 1`);
    await sleep(500);
  };
  /** The layout's facts: the strip's direction, the slide's drawn width, overflow, where the New slide control is. */
  const layout = () =>
    app.run(`(() => {
      const film = document.querySelector(${Q(".dlv-od-film")});
      const slide = document.querySelector(${Q(".dlv-od-slide")})?.getBoundingClientRect();
      const deck = document.querySelector(${Q(".dlv-office-deck")})?.getBoundingClientRect();
      return {
        placement: document.querySelector(${J(MAIN)})?.dataset.placement ?? null,
        deck: deck ? Math.round(deck.width) : null,
        film: film ? getComputedStyle(film).display : null,
        filmWidth: film ? Math.round(film.getBoundingClientRect().width) : null,
        slide: slide ? { w: Math.round(slide.width), h: Math.round(slide.height) } : null,
        overflowX: document.documentElement.scrollWidth > innerWidth + 1,
        off: [...document.querySelectorAll(${Q(".dlv-sp-off")})].map((e) => e.textContent.trim()),
        // New slide pinned at the strip's end: the slide in view's tile lands clear of it (a column: above it; a row: before
        // it), and across the top it is opaque over the strip's whole height and 4px past the pictures (their rings, the
        // current one's 4px, never show beside it).
        ...(() => {
          const pinEl = film?.querySelector("li.dlv-sp-new-li");
          const cur = film?.querySelector(".dlv-film[aria-current=true]")?.closest("li")?.getBoundingClientRect();
          if (!film || !pinEl || !cur) return { clear: null, cover: null };
          const pin = pinEl.getBoundingClientRect();
          const row = getComputedStyle(film).display === "flex";
          const thumb = film.querySelector("li:not(.dlv-sp-new-li)")?.getBoundingClientRect();
          const bg = getComputedStyle(pinEl).backgroundColor;
          return {
            clear: row ? cur.right <= pin.left + 0.5 : cur.bottom <= pin.top + 0.5,
            cover: row ? !!thumb && pin.top <= thumb.top - 4 && pin.bottom >= thumb.bottom + 4 && !/^(transparent|rgba\\(0, 0, 0, 0\\))$/.test(bg) : null,
          };
        })(),
        // The surface's steer foot (one line at rest; the edits' chip and the composer once the deck holds an edit).
        steer: Math.round(document.querySelector(${Q(".dlv-steer-foot")})?.getBoundingClientRect().height ?? 0),
        // Where the height goes: from the stage up, each level's shown boxes and their heights (* the one holding it).
        chrome: innerHeight < 600 ? (() => {
          const levels = [];
          for (let e = document.querySelector(${Q(".dlv-od-stage")}); e && e.parentElement && e !== document.body; e = e.parentElement) {
            levels.push([...e.parentElement.children].filter((c) => c.getClientRects().length).map((c) => (c === e ? "*" : "") + String(c.className || c.tagName).split(" ").slice(0, 2).join(".") + ":" + Math.round(c.getBoundingClientRect().height)).join(" "));
          }
          return levels;
        })() : undefined,
      };
    })()`);
  const shot = async (name, facts) => {
    await settled();
    await sleep(250);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    const f = newFaults();
    faults.push(...f.map((text) => ({ name, text })));
    manifest.push({ name, ...facts, faults: f.length });
    console.log(`SHOT ${name} ${J(facts)}`);
  };

  for (const d of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      const base = `slides-followup-${d.name}-${theme}`;

      // 1. Regional Plan: every slide kept by the map, New slide on all the same; + makes Title and body after the slide
      //    in view, shown with its title picked.
      await open(ids.regional);
      const s0 = await slideCount();
      const before = await layout();
      assert.deepEqual(before.off, [], `${base}: New slide on, no reason shown (${J(before)})`);
      const plus = await center(`${MAIN} .dlv-sp-new-add`);
      assert.ok(plus, `${base}: New slide on screen`);
      assert.equal(await app.run(`document.querySelector(${Q(".dlv-sp-new-add")}).disabled`), false, `${base}: New slide on a deck whose every slide is kept`);
      await click(plus.x, plus.y);
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0 + 1}`);
      await until(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() === "2"`);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === 2`);
      await sleep(600);
      const made = await layout();
      assert.equal(made.overflowX, false, `${base}: no page overflow (${J(made)})`);
      // On its side the strip is a column. (The slide's size is held on the Find picture below, with no edit held: an edit
      // grows the surface's steer foot, outside the deck, to the edits' chip and the composer, and that height is the
      // surface's to give back; it is recorded here as `steer`.)
      if (d.name === "phone-landscape") check(made.film === "grid", `${base}: on its side the strip is a column (${J(made)})`);
      if (d.name === "phone") check(made.film === "flex", `${base}: upright, the strip runs across the top (${J(made)})`);
      check(made.clear === true, `${base}: the new slide's tile clear of New slide pinned at the strip's end (${J(made)})`);
      if (made.film === "flex") check(made.cover === true, `${base}: New slide pinned across the top is opaque over the strip's height (${J(made)})`);
      await shot(`${base}-new-slide`, { device: d.name, theme, slides: [s0, s0 + 1], ...made });
      // One Undo takes it away (the deck as it was for the next surface).
      await focusDeck();
      await key("z", "KeyZ", 90, 2);
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0}`);

      // 2. Launch Review at rest (no edit held, Find closed): on the phone on its side, the slide beside the column.
      await open(ids.launch);
      if (d.name === "phone-landscape") {
        const rest = await layout();
        check(rest.film === "grid", `${base}: on its side the strip is a column (${J(rest)})`);
        check(rest.slide.w >= 300, `${base}: at rest, the slide at least 300px wide (${J(rest)})`);
        assert.equal(rest.overflowX, false, `${base}: no page overflow`);
        await shot(`${base}-rest`, { device: d.name, theme, ...rest });
      }
      // 3. Find "2025" counts the typed words only; the fields' dates are passed by.
      await focusDeck();
      await key("h", "KeyH", 72, 2);
      await until(`!!document.querySelector(${Q(".dlv-sp-find")})`);
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await app.send("Input.insertText", { text: "2025" });
      await until(`/^\\d+ \\/ \\d+$/.test(document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? "")`);
      const counter = await app.run(`document.querySelector(${Q(".dlv-sp-find-n")}).textContent.trim()`);
      assert.equal(counter, "1 / 2", `${base}: the two typed, never the two fields' dates`);
      const found = await layout();
      assert.equal(found.overflowX, false, `${base}: no page overflow`);
      if (d.name === "phone-landscape") check(found.film === "grid", `${base}: on its side the strip is a column (${J(found)})`);
      await shot(`${base}-find`, { device: d.name, theme, counter, ...found });
      if (d.name === "desktop" && theme === "dark") {
        // Replace all goes in whole (never refused for a field), and one Undo takes it back.
        await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label='Replace with']")}).focus(), true)`);
        await app.send("Input.insertText", { text: "2026" });
        const all = await app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-sp-find-btn")})].find((x) => x.textContent.trim() === "Replace all"); if (!b || b.disabled) return false; b.click(); return true; })()`);
        assert.ok(all, "Replace all pressed");
        await until(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() === "0 / 0"`);
        const titles = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].map((b) => b.getAttribute("aria-label"))`);
        console.log(`# Replace all 2025 → 2026: ${J(titles)}`);
        await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
        await key("a", "KeyA", 65, 2);
        await app.send("Input.insertText", { text: "12/20/2025" });
        await sleep(400);
        const dates = await app.run(`document.querySelector(${Q(".dlv-sp-find-n")}).textContent.trim()`);
        assert.equal(dates, "0 / 0", "the fields' dates never found, and never replaced");
        manifest.push({ name: `${base}-replace-all`, replaced: true, dates });
        await focusDeck();
        await key("z", "KeyZ", 90, 2);
        await sleep(800);
      }
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")})?.focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-sp-find")})`).catch(() => undefined);
      await focusDeck();
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-od-hit.is-picked")})`).catch(() => undefined);

      // 4. Background: its menu open, a swatch highlighted by the keyboard; its plate against the menu's ground.
      const bg = await center(`${MAIN} .dlv-sp-bg`);
      assert.ok(bg, `${base}: Background in the bar`);
      await click(bg.x, bg.y);
      await until(menuOpen);
      for (let i = 0; i < 4 && !(await app.run(`!!document.querySelector("[role=menu] .dlv-sp-swatch[data-highlighted]")`)); i++) {
        await key("ArrowDown", "ArrowDown", 40);
        await sleep(150);
      }
      await until(`!!document.querySelector("[role=menu] .dlv-sp-swatch[data-highlighted]")`, 5_000);
      const plate = await app.run(`(() => {
        const sw = document.querySelector("[role=menu] .dlv-sp-swatch[data-highlighted]");
        // The ground the menu draws (its own, or the nearest box round it that draws one).
        let menu = sw.closest("[role=menu]");
        while (menu.parentElement && /^(transparent|rgba\\(0, 0, 0, 0\\))$/.test(getComputedStyle(menu).backgroundColor)) menu = menu.parentElement;
        const num = (c) => (c.match(/[\\d.]+/g) ?? []).map(Number);
        const a = getComputedStyle(sw).backgroundColor, g = getComputedStyle(menu).backgroundColor;
        // The plate over the ground, as drawn: rgb() or color(srgb …) with its alpha.
        const [r, gg, b, al = 1] = a.startsWith("color(") ? num(a.replace("srgb", "")).map((v, i) => (i < 3 ? v * 255 : v)) : num(a);
        const [R, G, B] = num(g);
        const mix = [r, gg, b].map((v, i) => Math.round(v * al + [R, G, B][i] * (1 - al)));
        return { swatch: a, menu: g, drawn: "rgb(" + mix.join(", ") + ")", step: Math.round(Math.max(...mix.map((v, i) => Math.abs(v - [R, G, B][i])))) };
      })()`);
      assert.notEqual(plate.swatch, plate.menu, `${base}: the highlighted swatch is not the menu's colour (${J(plate)})`);
      assert.ok(plate.step >= 18, `${base}: the plate reads on the menu's ground (${J(plate)})`);
      await shot(`${base}-swatch`, { device: d.name, theme, plate });
      await closeMenus();
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
} finally {
  writeFileSync(join(out, "manifest.json"), JSON.stringify({ faults, misses, shots: manifest }, null, 2));
  await app.close();
}
console.log(`# ${manifest.length} facts, ${faults.length} faults, ${misses.length} layout misses`);
if (faults.length || misses.length) {
  for (const f of faults) console.log(`FAULT ${f.name}: ${f.text}`);
  process.exitCode = 1;
}
