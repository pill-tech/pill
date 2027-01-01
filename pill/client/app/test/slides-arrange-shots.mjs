// Slides inspector, Arrange cleaned up (#42861): pictures for the 4-layer gate's visual audit and the owner's sign-off,
// taken in the real app (the demo hub, the built client, the deck opened as a deliverable), with each picture's facts
// measured and held beside it (`manifest.json`). The deck is made with the real engine (the prebuilt pill-office-wasm):
// four slides, each with its title, a wide text box and a note at the right, so a shape is picked on a slide that
// holds several.
//
// On each surface (iPad on its side 1366×1024, Tablet 834×1194 and Phone 390×844 under a finger; Desktop 1440×900 with
// a mouse; the iPad on its side right to left), Dark and Light (right to left: Dark): the text box picked, the inspector
// scrolled (down beside the slide, sideways in the bar under it) until Arrange shows whole, a picture of the screen and
// one of the inspector alone. On the iPad and the desktop, Dark: W+ wider pressed (the readout follows, a step back puts
// it back); every shape picked (Position alone) on the desktop (Dark and Light), the iPad and the phone's bar (Dark). On
// the desktop, Dark and Light, a cell's three states: the mouse over a Position cell (only when every surface asked has
// a mouse, SHOTS_DEVICES=desktop: Chrome then starts as one that hovers, browser.mjs HOVER_FLAGS; a headless shell has
// none otherwise, and the app's (hover:hover) fills never show), the keyboard on a cell (Tab: it holds the focus, a tone
// step and no ring, as everywhere in the app since design/no-focus-outline.css), and the frontmost shape picked (the
// note) so Bring to front and Bring forward fade their glyphs, never the cell. The facts held: no uncaught fault, no page
// overflow; beside the slide, Position, W, H and Order share both edges (1px) and nothing runs off the panel's side; in
// the bar, nothing scrolls down; under a finger, every Arrange step 44px or more; many picked, Size and Order gone; no
// line between two cells; Position's four steps left, right, up, down from left to right on
// every page (right to left too: they are physical), while Order turns with a right-to-left page.
//
//   CHROME=… node test/slides-arrange-shots.mjs <folder>        (the release pill-hub and the app built first)
//   CHROME=… SHOTS_DEVICES=desktop node test/slides-arrange-shots.mjs <folder>-desktop   (with the hover pictures)

import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { openApp, saidSince } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "slides-arrange-shots");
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
  { name: "ipad-landscape", width: 1366, height: 1024, touch: true, mobile: false, themes: ["dark", "light"], wider: "dark", many: ["dark"] },
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, themes: ["dark", "light"], wider: "dark", many: ["dark", "light"], states: ["dark", "light"] },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false, themes: ["dark", "light"] },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, themes: ["dark", "light"], many: ["dark"] },
  { name: "rtl", width: 1366, height: 1024, touch: true, mobile: false, themes: ["dark"], rtl: true },
];
const DEVICES = ALL_DEVICES.filter((d) => !ONLY || ONLY.includes(d.name));
// A mouse that hovers: only with no finger among the surfaces (the flags set the pointer for the whole browser).
const HOVER = DEVICES.every((d) => !d.touch);
const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

// ------------------------------------------------------------------------------------------------- the deck

const [D] = await loadMany(["deliverables/office/deckModel"]);
const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
const apply = (b, ops) => glue.apply_operations(b, J(ops));

const DECK = (() => {
  let b = glue.create_blank("pptx");
  const title = glue.inspect_document(b).deck.slides[0].shapes.find((x) => x.has_text_frame);
  b = apply(b, [
    { op: "pptx_replace_shape_text", slide_index: 0, shape: { index: title.shape_index }, new_text: "Quarterly review" },
    { op: "pptx_add_text_box", slide_index: 0, x: 914400, y: 4114800, cx: 6400800, cy: 914400, text: "Revenue up 18% on the quarter" },
    { op: "pptx_add_text_box", slide_index: 0, x: 8_534_400, y: 457_200, cx: 3_048_000, cy: 685_800, text: "Draft for the board" },
    { op: "pptx_duplicate_slide", slide_index: 0 },
    { op: "pptx_duplicate_slide", slide_index: 1 },
    { op: "pptx_duplicate_slide", slide_index: 2 },
    { op: "pptx_replace_shape_text", slide_index: 1, shape: { index: title.shape_index }, new_text: "Where we stand" },
    { op: "pptx_replace_shape_text", slide_index: 2, shape: { index: title.shape_index }, new_text: "Three steps" },
    { op: "pptx_replace_shape_text", slide_index: 3, shape: { index: title.shape_index }, new_text: "What we ask" },
  ]);
  return Buffer.from(b);
})();
const inspected = glue.inspect_document(DECK);
const SIZE = D.slideSize(inspected.deck);
const s0 = inspected.deck.slides[0];
const BOX = s0.shapes.find((x) => x.text === "Revenue up 18% on the quarter");
assert.ok(BOX && s0.shapes.length >= 3, "the first slide holds its title, the text box and the note");
const BOX_KEY = D.shapeKeyOf(s0.slide_id, BOX);
// The note, added last: the frontmost shape, so it can be sent back but never brought further forward.
const NOTE = s0.shapes.find((x) => x.text === "Draft for the board");
assert.ok(NOTE && NOTE.shape_index === Math.max(...s0.shapes.map((x) => x.shape_index)), "the note is frontmost");
const NOTE_KEY = D.shapeKeyOf(s0.slide_id, NOTE);
const POSITION = ["Move shape left", "Move shape right", "Move shape up", "Move shape down"];
const ORDER = D.Z_ORDERS.map((z) => z.label);

// ------------------------------------------------------------------------------------------------- the app

const app = await openApp({ width: 1440, height: 900, listen: true, hover: HOVER });
const manifest = [];
const faults = [];
try {
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Slides arrange ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
  const id = registerKept(app.hub, { project, thread, name: "Quarterly Review.pptx", mime: PPTX, bytes: DECK });
  const MAIN = "section.dlv:not([data-placement=inline])";
  const Q = (sel) => J(`${MAIN} ${sel}`);
  const until = (expr, ms = 15_000) => app.until(expr, ms);
  const mouse = (type, x, y, modifiers = 0) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, modifiers });
  const key = (k, code, vk, modifiers = 0) =>
    app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const press = async (touch, x, y) => {
    if (touch) {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      await mouse("mousePressed", x, y);
      await mouse("mouseReleased", x, y);
    }
  };
  const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
  /** What the page threw or logged as an error since the last look (the network's own lines left out). */
  let since = () => app.said;
  const newFaults = () => {
    const fresh = since().filter((m) => m.level === "error" && !String(m.text).startsWith("[network]"));
    since = saidSince(app.said);
    return fresh.map((m) => String(m.text).slice(0, 300));
  };
  const open = async () => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
    await until(`!!document.querySelector(${Q(".dlv-office-deck .dlv-od-pick img")})`, 45_000);
    await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length >= 3`);
    await sleep(500);
  };
  const pickBox = async (touch, shape = BOX_KEY) => {
    const at = await app.run(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${shape}"]`)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    assert.ok(at, `the shape ${shape} is on the canvas`);
    await press(touch, at.x, at.y);
    await until(`!!document.querySelector(${Q(".dlv-od-panel .dlv-od-arrange")})`);
    await sleep(400);
  };
  /** Arrange brought into view inside the inspector: down beside the slide (Delete shape under it too); sideways in the
   *  bar, its start at the bar's start, or (`end`) its end at the bar's end. */
  const reveal = (end = false) =>
    app.run(`(() => {
      const p = document.querySelector(${Q(".dlv-od-panel")});
      const a = p.querySelector(".dlv-od-arrange");
      const pr = p.getBoundingClientRect();
      if (p.classList.contains("is-panel")) {
        const last = p.querySelector(".dlv-od-group-end") ?? a;
        const down = last.getBoundingClientRect().bottom - pr.bottom + 12;
        if (down > 0) p.scrollTop += down;
        const up = a.getBoundingClientRect().top - pr.top - 8;
        if (up < 0) p.scrollTop += up;
      } else {
        const rtl = getComputedStyle(p).direction === "rtl";
        const ar = a.getBoundingClientRect();
        const atStart = rtl ? ar.right - pr.right + 12 : ar.left - pr.left - 12;
        const atEnd = rtl ? ar.left - pr.left - 12 : ar.right - pr.right + 12;
        p.scrollLeft += ${end} ? atEnd : atStart;
      }
      return { top: Math.round(p.scrollTop), left: Math.round(p.scrollLeft) };
    })()`);
  /** The inspector's facts, Arrange's above all: its shown sub-labels and named groups, the live W and H, each rail's
   *  edges, every step under 44px, and whether the panel runs off its side or down. */
  const facts = () =>
    app.run(`(() => {
      const p = document.querySelector(${Q(".dlv-od-panel")});
      const a = p && p.querySelector(".dlv-od-arrange");
      if (!a) return null;
      const shown = (e) => e.getClientRects().length > 0;
      const v = (i) => a.querySelector(".dlv-od-dim:nth-child(" + i + ") .dlv-od-dim-v")?.textContent.trim() ?? null;
      const pr = p.getBoundingClientRect();
      const ar = a.getBoundingClientRect();
      const rails = [...a.querySelectorAll(".dlv-od-seg, .dlv-od-dim")].map((e) => { const r = e.getBoundingClientRect(); return { group: e.closest("[role=group]")?.getAttribute("aria-label") ?? null, l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10 }; });
      const spread = (k) => (rails.length ? Math.max(...rails.map((r) => r[k])) - Math.min(...rails.map((r) => r[k])) : null);
      // Each framed four-cell rail: its direction and its steps in the order they sit, left to right on the screen.
      const seg = (name) => {
        const g = a.querySelector('.dlv-od-seg[aria-label="' + name + '"]');
        if (!g) return null;
        const cells = [...g.querySelectorAll("button")].map((b) => { const r = b.getBoundingClientRect(); return { label: b.getAttribute("aria-label"), x: Math.round(r.left * 10) / 10, disabled: b.disabled }; });
        return { dir: getComputedStyle(g).direction, cells, leftToRight: [...cells].sort((p, q) => p.x - q.x).map((c) => c.label) };
      };
      return {
        mode: p.classList.contains("is-panel") ? "panel" : "bar",
        dir: getComputedStyle(p).direction,
        heading: p.querySelector(".dlv-od-panel-h")?.textContent.trim() ?? null,
        labels: [...a.querySelectorAll(".dlv-od-sublabel")].filter(shown).map((e) => e.textContent.trim()),
        groups: [...a.querySelectorAll("[role=group]")].map((g) => g.getAttribute("aria-label")),
        w: v(1),
        h: v(2),
        rails,
        position: seg("Position"),
        order: seg("Order"),
        edges: { left: spread("l"), right: spread("r") },
        steps: [...a.querySelectorAll("button")].map((b) => { const r = b.getBoundingClientRect(); return { label: b.getAttribute("aria-label"), w: Math.round(r.width), h: Math.round(r.height) }; }),
        panel: { w: Math.round(pr.width), h: Math.round(pr.height), overX: p.scrollWidth > p.clientWidth + 1, overY: p.scrollHeight > p.clientHeight + 1, arrangeOverX: a.scrollWidth > a.clientWidth + 1 },
        arrangeShown: ar.top >= pr.top - 1 && ar.bottom <= pr.bottom + 1 && ar.left >= pr.left - 1 && ar.right <= pr.right + 1,
        pageOverX: document.documentElement.scrollWidth > innerWidth + 1,
      };
    })()`);
  const holds = (base, d, f, { many = false } = {}) => {
    check(f.pageOverX === false, `${base}: no page overflow`);
    if (many) {
      check(J(f.groups) === J(["Position"]) && f.w === null, `${base}: many picked keep Position alone (${J(f.groups)})`);
      check(!f.labels.includes("Size") && !f.labels.includes("Order"), `${base}: no Size or Order name for many (${J(f.labels)})`);
    } else {
      check(J(f.groups) === J(["Position", "Size", "Order"]), `${base}: Position, Size and Order (${J(f.groups)})`);
      check(f.w === D.inches(BOX.bounds.cx) && f.h === D.inches(BOX.bounds.cy), `${base}: W and H read the shape (${f.w}, ${f.h})`);
    }
    if (f.mode === "panel") {
      check(f.arrangeShown, `${base}: Arrange shows whole in the panel (${J(f.panel)})`);
      check(J(f.labels) === J(many ? ["Position"] : ["Position", "Size", "Order"]), `${base}: each rail named beside the slide (${J(f.labels)})`);
      check(f.edges.left <= 1 && f.edges.right <= 1, `${base}: the rails share both edges (${J(f.rails)})`);
      check(!f.panel.overX && !f.panel.arrangeOverX, `${base}: nothing runs off the panel's side`);
    } else {
      check(f.labels.length === 0, `${base}: no names in the bar (${J(f.labels)})`);
      check(!f.panel.overY, `${base}: the bar never scrolls down (${J(f.panel)})`);
    }
    if (d.touch) {
      const small = f.steps.filter((s) => s.w < 44 || s.h < 44);
      check(small.length === 0, `${base}: every Arrange step 44px or more under a finger (${J(small)})`);
    }
    if (d.rtl) check(f.dir === "rtl", `${base}: the inspector runs right to left`);
    // Position is physical on every page: left, right, up, down from left to right on the screen.
    check(f.position?.dir === "ltr" && J(f.position.leftToRight) === J(POSITION), `${base}: Position runs left, right, up, down from left to right (${J(f.position)})`);
    if (!many) {
      // Order turns with the page: from the start edge (the right, right to left) Bring to front … Send to back.
      const want = f.dir === "rtl" ? [...ORDER].reverse() : ORDER;
      check(f.order?.dir === f.dir && J(f.order.leftToRight) === J(want), `${base}: Order runs with the page, ${f.dir} (${J(f.order)})`);
      if (d.rtl) check(f.order.cells[0].x > f.order.cells[f.order.cells.length - 1].x, `${base}: Order's first step sits right of its last`);
    }
  };
  /** One Arrange cell's look, as drawn: its fill, any outline or line beside it, and whether its glyph is faded. */
  const cellLook = (label) =>
    app.run(`(() => {
      const b = document.querySelector(${Q(`.dlv-od-arrange button[aria-label="${label}"]`)});
      if (!b) return null;
      const s = getComputedStyle(b);
      const ic = b.querySelector(".ic");
      const seg = b.closest(".dlv-od-seg, .dlv-od-dim");
      const r = b.getBoundingClientRect();
      const sr = seg.getBoundingClientRect();
      return {
        label: ${J(label)},
        bg: s.backgroundColor,
        hover: b.matches(":hover"),
        focusVisible: b.matches(":focus-visible"),
        outline: s.outlineStyle + " " + s.outlineWidth,
        // The cell stands whole inside its clipped rail.
        cellInside: r.left >= sr.left - 0.5 && r.right <= sr.right + 0.5 && r.top >= sr.top - 0.5 && r.bottom <= sr.bottom + 0.5,
        disabled: b.disabled,
        opacity: s.opacity,
        glyph: ic ? getComputedStyle(ic).opacity : null,
        hairline: s.borderInlineStartWidth + " " + s.borderInlineStartStyle,
      };
    })()`);
  /** An Arrange step that can be pressed: an edit still landing turns the steps off for a moment. */
  const ready = (label) => until(`document.querySelector(${Q(`.dlv-od-arrange button[aria-label="${label}"]`)})?.disabled === false`);
  const shot = async (name, facts, { crop = true } = {}) => {
    await settled();
    await sleep(250);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    const files = [`${name}.png`];
    if (crop) {
      // The inspector alone (its panel or bar), at the device's scale: the audit's close look.
      const r = await app.run(`(() => { const r = document.querySelector(${Q(".dlv-od-panel")}).getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
      const c = await app.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } });
      writeFileSync(join(out, `${name}-inspector.png`), Buffer.from(c.data, "base64"));
      files.push(`${name}-inspector.png`);
    }
    const f = newFaults();
    faults.push(...f.map((text) => ({ name, text })));
    manifest.push({ name, files, ...facts, faults: f.length });
    console.log(`SHOT ${name} ${J({ ...facts, rails: undefined, steps: undefined })}`);
  };

  for (const d of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of d.themes) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), sessionStorage.clear(), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      if (d.rtl) await app.run(`(document.documentElement.setAttribute("dir", "rtl"), true)`);
      const base = `slides-arrange-${d.name}-${theme}`;
      await open();
      if (d.touch) assert.equal(await app.run(`matchMedia("(pointer: coarse)").matches`), true, `${base}: a finger`);

      // 1. The text box picked, Arrange brought into view.
      await pickBox(d.touch);
      const scrolled = await reveal();
      await sleep(200);
      const one = await facts();
      holds(base, d, one);
      await shot(`${base}-single`, { device: d.name, theme, viewport: [d.width, d.height], touch: d.touch, scrolled, ...one });
      if (one.mode === "bar" && !one.arrangeShown) {
        // Wider than the screen: the bar scrolled on to Arrange's end (Size and Order) for a second look.
        const scrolledEnd = await reveal(true);
        await sleep(200);
        const end = await facts();
        holds(`${base}-single-end`, d, end);
        await shot(`${base}-single-end`, { device: d.name, theme, viewport: [d.width, d.height], touch: d.touch, scrolled: scrolledEnd, ...end });
      }

      // 2. W+ wider: the readout follows the shape (1% of the slide); W− narrower puts it back.
      if (d.wider === theme) {
        const btn = (label) => app.run(`(document.querySelector(${Q(`.dlv-od-arrange button[aria-label="${label}"]`)}).click(), true)`);
        const wantW = D.inches(BOX.bounds.cx + SIZE.w * 0.01);
        await ready("W+ wider");
        await btn("W+ wider");
        let followed = true;
        await until(`document.querySelector(${Q(".dlv-od-dim:nth-child(1) .dlv-od-dim-v")})?.textContent.trim() === ${J(wantW)}`).catch(() => (followed = false));
        check(followed, `${base}: W reads ${wantW} after W+ wider`);
        const wide = await facts();
        await shot(`${base}-wider`, { device: d.name, theme, viewport: [d.width, d.height], touch: d.touch, pressed: "W+ wider", want: wantW, ...wide });
        await ready("W− narrower");
        await btn("W− narrower");
        let back = true;
        await until(`document.querySelector(${Q(".dlv-od-dim:nth-child(1) .dlv-od-dim-v")})?.textContent.trim() === ${J(D.inches(BOX.bounds.cx))}`).catch(() => (back = false));
        check(back, `${base}: W− narrower puts W back`);
      }

      // 3. A cell's states (the desktop, a mouse and a keyboard): hovered, reached by Tab, and faded when it can't act.
      if (d.states?.includes(theme)) {
        const meta = { device: d.name, theme, viewport: [d.width, d.height], touch: d.touch };
        await reveal();
        if (HOVER) {
          const rest = await cellLook("Move shape right");
          const at = await app.run(`(() => { const r = document.querySelector(${Q('.dlv-od-arrange button[aria-label="Move shape right"]')}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y, button: "none", buttons: 0 });
          await sleep(300);
          const hovered = await cellLook("Move shape right");
          const canHover = await app.run(`matchMedia("(hover: hover)").matches`);
          check(canHover && hovered.hover, `${base}: a mouse that hovers rests on Move shape right (${canHover})`);
          check(hovered.bg !== rest.bg, `${base}: a hovered cell fills (${rest.bg} → ${hovered.bg})`);
          await shot(`${base}-hover`, { ...meta, state: "hover", canHover, rest, cell: hovered, ...(await facts()) });
        } else console.log(`SKIP ${base}-hover: a finger among the surfaces (SHOTS_DEVICES=desktop takes it)`);
        // Off the panel, then Tab from Move shape left: the keyboard on Move shape right. A tone step (deliverables.css)
        // and no ring (the owner's rule, design/no-focus-outline.css): the focus moves, the cell stays whole.
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: d.height - 2, button: "none", buttons: 0 });
        await ready("Move shape left");
        const unfocused = await cellLook("Move shape right");
        await app.run(`(document.querySelector(${Q('.dlv-od-arrange button[aria-label="Move shape left"]')}).focus(), true)`);
        await key("Tab", "Tab", 9);
        await sleep(200);
        const focused = await cellLook("Move shape right");
        const onIt = await app.run(`document.activeElement?.getAttribute("aria-label") ?? null`);
        check(onIt === "Move shape right" && focused.focusVisible, `${base}: Tab puts the keyboard on Move shape right (${onIt}, ${J(focused)})`);
        check(focused.outline.startsWith("none") && focused.cellInside, `${base}: no focus ring, the cell whole (${J(focused)})`);
        check(focused.bg !== unfocused.bg, `${base}: the keyboard's cell steps up a tone (${unfocused.bg} → ${focused.bg})`);
        await shot(`${base}-focus`, { ...meta, state: "focus-visible", rest: unfocused, cell: focused, ...(await facts()) });

        // The note (frontmost): Bring to front and Bring forward can't act; their glyphs fade (.38), the cell
        // stays whole, with nothing drawn between it and the next.
        await app.run(`(document.activeElement?.blur(), true)`);
        await pickBox(d.touch, NOTE_KEY);
        await until(`document.querySelector(${Q('.dlv-od-arrange button[aria-label="Bring to front"]')})?.disabled === true`);
        await reveal();
        await sleep(200);
        const looks = [];
        for (const label of ORDER) looks.push(await cellLook(label));
        const off = looks.filter((l) => l.disabled).map((l) => l.label);
        check(J(off) === J(["Bring to front", "Bring forward"]), `${base}: the frontmost shape can't come further forward (${J(off)})`);
        for (const l of looks.filter((x) => x.disabled)) check(l.opacity === "1" && l.glyph === "0.38", `${base}: ${l.label} fades its glyph, never the cell (${J(l)})`);
        check(looks.every((l) => l.hairline.startsWith("0px")), `${base}: no line between two cells (${J(looks[1])})`);
        await shot(`${base}-disabled`, { ...meta, state: "disabled", picked: "note", cells: looks, ...(await facts()) });
      }

      // 4. Every shape picked (Cmd/Ctrl+A on the deck): Position alone.
      if (d.many?.includes(theme)) {
        await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
        await key("a", "KeyA", 65, 2);
        await until(`/^\\d+ shapes$/.test(document.querySelector(${Q(".dlv-od-panel-h")})?.textContent.trim() ?? "")`);
        await sleep(400);
        await reveal();
        const many = await facts();
        holds(`${base}-many`, d, many, { many: true });
        await shot(`${base}-many`, { device: d.name, theme, viewport: [d.width, d.height], touch: d.touch, ...many });
      }
      await app.run(`(document.querySelector(${Q(".dlv-office-deck")})?.focus(), true)`);
      await key("Escape", "Escape", 27);
      await sleep(300);
      if (d.rtl) await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
} finally {
  writeFileSync(join(out, "manifest.json"), JSON.stringify({ faults, misses, shots: manifest }, null, 2));
  await app.close();
}
console.log(`# ${manifest.length} pictures, ${faults.length} faults, ${misses.length} layout misses`);
if (faults.length || misses.length) {
  for (const f of faults) console.log(`FAULT ${f.name}: ${f.text}`);
  process.exitCode = 1;
}
