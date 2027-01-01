// What the short, wide surface's suites share (deliverables-short-wide-browser.test.mjs, deliverables-short-wide-shots.mjs):
// the app on the demo hub with the File Format Showcase seeded, a screen's size and pointer, a file opened, Find in file
// asked for as a person does, a note left waiting to send, and what a surface measures (`MEASURE`).

import { createHash } from "node:crypto";
import { cmd, hubRead, registerKept, uploadKept } from "./deliverables-seed.mjs";

const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const MAIN = "section.dlv:not([data-placement=inline])";
export const DEVICES = {
  side: { name: "932×430", width: 932, height: 430, touch: true, mobile: true },
  small: { name: "640×360", width: 640, height: 360, touch: true, mobile: true },
  low: { name: "667×375", width: 667, height: 375, touch: true, mobile: true },
  phone: { name: "390×844", width: 390, height: 844, touch: true, mobile: true },
  upright: { name: "834×1194", width: 834, height: 1194, touch: true, mobile: false },
  desk: { name: "1440×900", width: 1440, height: 900, touch: false, mobile: false },
  tablet: { name: "1194×834", width: 1194, height: 834, touch: true, mobile: false },
  split: { name: "1280×380", width: 1280, height: 380, touch: false, mobile: false },
};
/** What each file is drawn with, once it can be worked in. */
export const READY = {
  pptx: ".dlv-office-deck .dlv-od-pick img",
  docx: ".dlv-office-docwrap [data-block]",
  xlsx: ".dlv-grid td",
  md: ".dla-md-body",
  ts: ".dla-code-a",
  pdf: ".dla-pdf-page canvas",
  mp4: ".dla-media",
};
/** The decks `seedDecks` makes are drawn, and measured, as the showcase's own is. */
READY.deck = READY.deckProposed = READY.signed = READY.pptx;
READY.sheet = READY.xlsx;
/** The file itself, what no Find may lie over: a slide's stage, a document's paper, a grid, a text, a page. */
export const PAPER = { pptx: ".dlv-od-stage", docx: ".dlv-office-doc", xlsx: ".dlv-grid-wrap", md: ".dla-md-body", ts: ".dla-code-a", pdf: ".dla-pdf-view" };
PAPER.deck = PAPER.deckProposed = PAPER.signed = PAPER.pptx;
PAPER.sheet = PAPER.xlsx;
/** Words each file holds. */
export const QUERY = { pptx: "launch", docx: "region", xlsx: "Gulf", md: "launch", ts: "seats", pdf: "launch" };
/** Any Find's field: an editor's own (each names its own), or the surface's. */
export const FIELD = ".dlv-docfind-input, .dlv-ss-find-q, .dlv-sp-find-input[aria-label=Find], .dlv-find-input";
const COUNT = "[role=status], .dlv-docfind-count, .dlv-ss-find-n, .dlv-sp-find-n";

/** In the page: the surface's bars, its file and its Find, in whole and tenths of a pixel; `paper` the file's own part. */
export const MEASURE = (paper) => `(() => {
  const R = (v) => Math.round(v * 10) / 10;
  const shown = (e) => !!e && e.getClientRects().length > 0;
  const box = (e) => { if (!shown(e)) return null; const b = e.getBoundingClientRect(); return { l: R(b.left), t: R(b.top), r: R(b.right), b: R(b.bottom), w: R(b.width), h: R(b.height) }; };
  const s = document.querySelector(${J(MAIN)});
  const q = (x) => s.querySelector(x);
  const bar = q(":scope > .dlv-bar"), center = q(".dlv-bar-slot[data-slot=center]");
  const field = [...document.querySelectorAll(${J(FIELD)})].find((e) => shown(e) && e.getAttribute("aria-label") !== "Replace with");
  const find = field?.closest(".dlv-mfind, .dlv-find, .dlv-docfind, .dlv-ss-find, .dlv-sp-find") ?? null;
  const file = q(${J(paper)});
  // The file as it is seen: a page scrolled up runs on under the bar, clipped by the surface's body.
  const seen = (e) => { const a = box(e), b = box(q(":scope > .dlv-body")); return a && b ? { ...a, l: Math.max(a.l, b.l), t: Math.max(a.t, b.t), r: Math.min(a.r, b.r), b: Math.min(a.b, b.b) } : a; };
  const over = (a, b) => (a && b ? R(Math.max(0, Math.min(a.b, b.b) - Math.max(a.t, b.t)) * (Math.min(a.r, b.r) > Math.max(a.l, b.l) ? 1 : 0)) : 0);
  // The presses in the bar that can be seen whole (a strip scrolled past its end cuts one): each at least a finger's.
  const presses = [...bar.querySelectorAll("button, label")].filter((e) => { if (!shown(e)) return false; const b = e.getBoundingClientRect(), c = e.closest("[data-strip], [data-slot]")?.getBoundingClientRect(); return !c || (b.left >= c.left - 1 && b.right <= c.right + 1); });
  const tools = [...(center?.querySelectorAll("button") ?? [])].filter(shown);
  return {
    placement: s.dataset.placement, shortWide: s.dataset.shortWide ?? null, narrow: "narrow" in s.dataset, coarse: matchMedia("(pointer: coarse)").matches,
    surface: box(s), bar: box(bar), row: box(q(":scope > .dlv-row > *")), body: box(q(":scope > .dlv-body")), foot: box(q(":scope > .dlv-foot")), send: box(q(".dlv-tray-foot .is-primary")),
    bottom: box([...s.querySelectorAll(":scope > .dlv-bottom")].find(shown)), center: box(center), tools: tools.length, first: box(tools[0]), title: box(q(".dlv-title")), cut: (q(".dlv-title-stem")?.scrollWidth ?? 0) > (q(".dlv-title-stem")?.clientWidth ?? 0),
    over: center ? center.scrollWidth - center.clientWidth : 0,
    slide: box(q(".dlv-od-slide")), film: shown(q(".dlv-od-film")) ? { ...box(q(".dlv-od-film")), as: getComputedStyle(q(".dlv-od-film")).display } : null, deckTools: box(q(".dlv-office-deck .dlv-office-tools")),
    file: box(file),
    find: box(find), findInBar: !!find && bar.contains(find), field: box(field), onFile: over(box(find), seen(file)), count: find?.querySelector(${J(COUNT)})?.textContent.trim() ?? null,
    replace: box(find?.querySelector(".dlv-mfind-by")), acts: [...(find?.querySelectorAll(".dlv-mfind-act") ?? [])].map(box).filter(Boolean), more: box(find?.querySelector(".dlv-mfind-more")),
    pdfBar: box(q(".pdfe-bar")), pdfRows: [...s.querySelectorAll(".pdfe-bar > *")].map(box).filter(Boolean),
    footReplace: box(q(".dlv-bottom-find .dlv-mfind-foot")),
    finds: [...document.querySelectorAll(".dlv-mfind-top, .dlv-find, .dlv-docfind:not(.dlv-mfind):not(.dlv-doclink), .dlv-ss-find:not(.dlv-mfind), .dlv-sp-find:not(.dlv-mfind)")].filter(shown).length,
    small: presses.filter((e) => Math.min(e.getBoundingClientRect().width, e.getBoundingClientRect().height) < 43.9).map((e) => e.getAttribute("aria-label") ?? e.className),
    past: [...bar.querySelectorAll("button, input, h2")].filter((e) => shown(e) && !e.closest("[data-slot=center]")).filter((e) => { const b = e.getBoundingClientRect(), a = bar.getBoundingClientRect(); return b.right > a.right + 0.5 || b.left < a.left - 0.5 || b.bottom > a.bottom + 0.5 || b.top < a.top - 0.5; }).map((e) => e.getAttribute("aria-label") ?? e.className),
    overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, s.scrollWidth - s.clientWidth, bar.scrollWidth - bar.clientWidth),
    focus: !document.activeElement || document.activeElement === document.body ? "body" : document.activeElement.getAttribute("aria-label") ?? String(document.activeElement.className),
  };
})()`;

/**
 * In the page: each line of chrome over and under the file (`h`, its rule left out), how tall each face drawn at rest in
 * it is, and how far the last of them ends from the surface's edge. A face is what is painted: a finger's clear edge
 * round it is not. (A track's chosen half is seated 2px inside its track: the track is the face.)
 */
export const LINES = `(() => {
  const s = document.querySelector(${J(MAIN)}), edge = s.getBoundingClientRect().right, R = (v) => Math.round(v * 10) / 10;
  const alpha = (c) => { const n = c.match(/[\\d.]+/g) ?? []; return n.length < 4 ? 1 : +n[3]; };
  const face = (e) => { const b = e.getBoundingClientRect(), c = getComputedStyle(e), in_ = (v) => (c.backgroundClip === "padding-box" ? parseFloat(v) || 0 : 0); return { h: R(b.height - in_(c.borderTopWidth) - in_(c.borderBottomWidth)), r: R(b.right - in_(c.borderRightWidth)) }; };
  const lines = { bar: ":scope > .dlv-bar", deck: ".dlv-office-deck .dlv-office-tools", formula: ".dlv-formula", view: ".dla-tools", foot: ":scope > .dlv-foot", strip: ".dlv-od-film .dlv-sp-new-li" };
  return Object.fromEntries(Object.entries(lines).map(([k, sel]) => [k, s.querySelector(sel)]).filter(([, e]) => e?.getClientRects().length).map(([k, e]) => {
    const c = getComputedStyle(e), faces = [...e.querySelectorAll("button, input, label, .dlv-formula-at, .dlv-sp-new")]
      .filter((x) => x.checkVisibility({ checkOpacity: true }) && x.getBoundingClientRect().width > 14 && !x.matches(".dlv-office-viewswitch > *, .dla-seg > *") && alpha(getComputedStyle(x).backgroundColor) > 0).map(face);
    return [k, { h: R(e.getBoundingClientRect().height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth)), faces: faces.map((f) => f.h), end: faces.length ? R(edge - Math.max(...faces.map((f) => f.r))) : null }];
  }));
})()`;

/**
 * In the page: Slides' tool row, which of its ends has more past it (as marked, and as it is), the fade drawn there, and
 * the band it stands on.
 */
export const FADE = `(() => {
  const s = document.querySelector(${J(MAIN)}), row = s.querySelector(".dlv-office-deck .dlv-office-tools"), band = row.parentElement, c = getComputedStyle(row), b = getComputedStyle(band);
  const run = row.scrollWidth - row.clientWidth, at = Math.min(run, Math.max(0, c.direction === "rtl" ? -row.scrollLeft : row.scrollLeft));
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
  return { more: row.hasAttribute("data-more"), scrolled: row.hasAttribute("data-scrolled"), run, at, mask: c.maskImage, ground: c.backgroundColor, bandMask: b.maskImage, bandGround: b.backgroundColor, panel: (() => { const p = document.createElement("i"); p.style.background = "var(--u-panel)"; s.append(p); const v = getComputedStyle(p).backgroundColor; p.remove(); return v; })(), row: box(row), band: box(band) };
})()`;

/**
 * In the page: the line that says a save failed, whichever editor's it is, and where its words' letters are drawn (`ink`,
 * not the box they are in): how far inside the line, how much of them is behind Retry, and what runs sideways. `lines`
 * counts where lines start, not boxes: right to left, a last full stop is a box of its own on its words' line.
 */
export const FAILED_WORDS = `(() => {
  const s = document.querySelector(${J(MAIN)}), n = [...s.querySelectorAll(".dlv-notice")].find((e) => e.getClientRects().length && e.querySelector(".dlv-retry"));
  if (!n) return null;
  const words = n.querySelector(":scope > span"), retry = n.querySelector(".dlv-retry").getBoundingClientRect(), row = n.getBoundingClientRect(), r = document.createRange();
  r.selectNodeContents(words);
  const ink = [...r.getClientRects()], hit = (b) => Math.max(0, Math.min(b.right, retry.right) - Math.max(b.left, retry.left)) * Math.max(0, Math.min(b.bottom, retry.bottom) - Math.max(b.top, retry.top));
  return { dir: getComputedStyle(n).direction, says: words.textContent, lines: new Set(ink.map((b) => Math.round(b.top))).size, over: Math.max(...ink.map(hit)), l: Math.min(...ink.map((b) => b.left)) - row.left, r: row.right - Math.max(...ink.map((b) => b.right)), t: Math.min(...ink.map((b) => b.top)) - row.top, b: row.bottom - Math.max(...ink.map((b) => b.bottom)),
    row: { w: row.width, h: row.height }, retry: { w: retry.width, h: retry.height, inRow: retry.left >= row.left - 0.6 && retry.right <= row.right + 0.6 && retry.top >= row.top - 0.6 && retry.bottom <= row.bottom + 0.6 },
    overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, s.scrollWidth - s.clientWidth, n.scrollWidth - n.clientWidth, words.scrollWidth - words.clientWidth) };
})()`;

/** In the page: the line that says an Office file's save failed, its words and its Retry. */
export const FAILED = `(() => {
  const n = document.querySelector(${J(`${MAIN} .dlv-office-failed`)}), box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height }; };
  return n && { row: box(n), words: box(n.querySelector(":scope > span")), retry: box(n.querySelector(".dlv-retry")), face: ((e) => { const c = getComputedStyle(e); return e.getBoundingClientRect().height - (c.backgroundClip === "padding-box" ? parseFloat(c.borderTopWidth) + parseFloat(c.borderBottomWidth) : 0); })(n.querySelector(".dlv-retry")), over: n.scrollWidth - n.clientWidth };
})()`;

/**
 * In the page: Slides' strip beside the slide. How far it runs sideways, how far the ring round the slide in view (4px
 * past its picture) is from the edge its scrollbar is on, and where a dragged slide's line would stand in a line of it.
 */
export const FILM = `(() => {
  const f = document.querySelector(${J(`${MAIN} .dlv-od-film`)}), rtl = getComputedStyle(f).direction === "rtl", b = f.getBoundingClientRect(), t = f.querySelector(".dlv-film[aria-current=true] .dlv-film-thumb").getBoundingClientRect();
  const li = f.querySelector(":scope > li"), was = li.getAttribute("data-drop");
  li.setAttribute("data-drop", "before");
  const c = getComputedStyle(li, "::after"), line = { l: parseFloat(c.left), r: parseFloat(c.right) };
  if (was === null) li.removeAttribute("data-drop"); else li.setAttribute("data-drop", was);
  const inner = { l: b.left + f.clientLeft, r: b.left + f.clientLeft + f.clientWidth };
  return { as: getComputedStyle(f).display, over: f.scrollWidth - f.clientWidth, ring: rtl ? t.left - 4 - inner.l : inner.r - t.right - 4, line: rtl ? { start: line.r, end: line.l } : { start: line.l, end: line.r } };
})()`;

/**
 * In the page: every save it sends from here on goes wrong, until it is loaded again. Its upload goes to the line's worker
 * as a command the hub does not know, so the hub refuses it before anything is committed (instant-autosave-shots.mjs
 * does so once).
 */
export const REFUSE_SAVES = `(() => {
  const P = Worker.prototype, post = P.postMessage;
  const walk = (o, seen, depth) => {
    if (!o || typeof o !== "object" || depth > 8 || seen.has(o) || ArrayBuffer.isView(o) || o instanceof ArrayBuffer || o instanceof Blob) return;
    seen.add(o);
    for (const k of Object.keys(o)) { if (o[k] === "attachment.upload") o[k] = "attachment.upload_refused"; else walk(o[k], seen, depth + 1); }
  };
  P.postMessage = function (m, ...rest) { try { walk(m, new WeakSet(), 0); } catch {} return post.call(this, m, ...rest); };
  return true;
})()`;

/** `bytes` (a zip) with `words` as its own comment: the same file, other bytes. */
const commented = (bytes, words) => {
  const b = Buffer.concat([bytes, Buffer.from(words, "utf8")]);
  b.writeUInt16LE(Buffer.byteLength(words), bytes.length - 2);
  return b;
};
/**
 * Two more of the showcase's deck, which has one revision there: `deck` with an older one, `deckProposed` with an older
 * one and a proposal waiting. And `signed`, the deck with a digital signature: view only as a whole. Put beside the
 * showcase's own files in `w.files`, as they are.
 */
async function seedDecks(hub, w) {
  const { showcaseFiles, signedPackage } = await import("../demo/deliverables-showcase.mjs");
  const { name, mime, revisions } = (await showcaseFiles()).find((f) => f.key === "pptx");
  const bytes = revisions[0].bytes;
  for (const [key, proposed] of [["deck", false], ["deckProposed", true]]) {
    const deliverable = registerKept(hub, { project: w.project, thread: w.thread, name, mime, bytes: commented(bytes, key) });
    const read = () => hubRead(hub, "deliverables.get", { deliverable });
    const revs = [read().head.id];
    for (const state of proposed ? ["committed", "proposed"] : ["committed"]) {
      const next = commented(bytes, `${key} ${state}`);
      const content_ref = { kind: "attachment", attachment: uploadKept(hub, name, mime, next) };
      cmd(hub, "deliverable.commit_revision", { deliverable, state, content_ref, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: `The deck, ${state}`, expect_head: read().head.id }, w.thread);
      revs.push(state === "proposed" ? read().proposed[0].id : read().head.id);
    }
    w.files[key] = { deliverable, name, revs, head: revs[1], proposal: proposed ? revs[2] : null };
  }
  const signed = "Launch Review Deck, signed.pptx";
  const deliverable = registerKept(hub, { project: w.project, thread: w.thread, name: signed, mime, bytes: signedPackage(bytes) });
  const head = hubRead(hub, "deliverables.get", { deliverable }).head.id;
  w.files.signed = { deliverable, name: signed, revs: [head], head, proposal: null };
}

/** A name with no space to break at, 96 characters for a workbook. */
export const unbroken = (ext) => `regional_launch_budget_the_second_draft_for_the_board_with_every_region_and_quarter_set_out.${ext}`;

/**
 * A workbook of its own with a long name, new each time: `w.files.sheet`. Two revisions and a proposal waiting, or
 * (`one`) its first revision alone, whose `Rev 1` is a plain chip and no button.
 */
let sheets = 0;
async function seedSheet(hub, w, { one = false, name = "Regional launch budget, the second draft for the board.xlsx" }) {
  const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === "xlsx");
  const at = ++sheets;
  const deliverable = registerKept(hub, { project: w.project, thread: w.thread, name, mime, bytes: commented(revisions[0].bytes, `sheet ${at}`) });
  const read = () => hubRead(hub, "deliverables.get", { deliverable });
  for (const state of one ? [] : ["committed", "proposed"]) {
    const next = commented(revisions[1].bytes, `sheet ${at} ${state}`);
    const content_ref = { kind: "attachment", attachment: uploadKept(hub, name, mime, next) };
    cmd(hub, "deliverable.commit_revision", { deliverable, state, content_ref, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: `The budget, ${state}`, expect_head: read().head.id }, w.thread);
  }
  w.files.sheet = { deliverable, name, head: read().head.id };
}

/** The showcase's Markdown or PDF (`kind`) once more, a file of its own under `name`, new each time: `w.files.own`. */
async function seedOwn(hub, w, kind, name) {
  const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === kind);
  const deliverable = registerKept(hub, { project: w.project, thread: w.thread, name, mime, bytes: revisions[0].bytes });
  w.files.own = { deliverable, name, head: hubRead(hub, "deliverables.get", { deliverable }).head.id };
}

/** The app on the demo hub with the showcase seeded, and what a person does with it. `dist`: another build of the app. */
export async function openShowcase({ dist = "", signal = null } = {}) {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, ...(dist ? { dist } : {}), signal });
  const w = await seedShowcase(app.hub, { log: () => {} });
  let d = null;
  const key = (k, code, vk, modifiers = 0) => app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const drawn = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
  /** The screen's size and pointer, the page as it is: a phone turned, a window drawn in. */
  const turn = async (to) => {
    d = to;
    const media = (hover, pointer) => [["hover", hover], ["any-hover", hover], ["pointer", pointer], ["any-pointer", pointer]].map(([name, value]) => ({ name, value }));
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.mobile, screenWidth: d.width, screenHeight: d.height });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: d.touch ? media("none", "coarse") : media("hover", "fine") });
    await sleep(400);
    await drawn();
  };
  /** The same, the app loaded afresh there, in Dark or in Light. */
  const device = async (to, mode = "dark") => {
    await turn(to);
    await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), window.__leaving = true, true)`);
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col, .main')", 30_000);
    await sleep(300);
  };
  /** `kind` opened afresh, away from any file first; `file`: another of its kind in `w.files`. */
  const open = async (kind, file = kind) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
    await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
    await sleep(650);
    await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files[file].deliverable)} } }), true)`);
    await app.until(`!!document.querySelector(${J(`${MAIN} :is(${READY[kind]})`)})`, 45_000);
    await sleep(1200);
    await drawn();
  };
  const press = async (find) => {
    const at = await app.run(`(() => { const e = ${find}; if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
    if (!at) throw new Error(`not drawn: ${find}`);
    if (d.touch) {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }] });
      await sleep(50);
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: type === "mouseMoved" ? 0 : 1 });
    }
    await sleep(250);
  };
  const menuOpen = `[...document.querySelectorAll("[role=menu]")].some((m) => m.getClientRects().length > 0)`;
  const item = `[...document.querySelectorAll("[role=menu] [role^=menuitem]")].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === "Find in file")`;
  const field = `[...document.querySelectorAll(${J(FIELD)})].find((e) => e.getClientRects().length > 0 && e.getAttribute("aria-label") !== "Replace with")`;
  /** More › Find in file, and `words` typed in its field. */
  const find = async (words = "") => {
    const more = `document.querySelector(${J(`${MAIN} [aria-label="More"]`)})`;
    await press(more);
    await app.until(menuOpen, 5_000).catch(() => app.run(`(${more}.click(), true)`));
    await app.until(`!!(${item})`, 5_000);
    await sleep(300);
    await press(item);
    await app.until(`!(${menuOpen})`, 5_000).catch(() => app.run(`((${item})?.click(), true)`));
    await app.until(`!!(${field}) && document.activeElement === (${field})`, 8_000);
    if (words) {
      await app.send("Input.insertText", { text: words });
      await key("Enter", "Enter", 13);
      await app.until(`/\\d/.test((${field})?.closest("form, [role=search], .dlv-docfind, .dlv-ss-find, .dlv-sp-find")?.querySelector(${J(COUNT)})?.textContent ?? "")`, 15_000);
    }
    await sleep(500);
    await drawn();
  };
  /** A PDF's editor on, with a tool that has settings of its own. */
  const editPdf = async () => {
    await press(`document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`);
    await app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-bar`)})`, 20_000);
    await app.run(`([...document.querySelectorAll(${J(`${MAIN} .pdfe-groups button`)})].find((b) => /draw|shape|text/i.test(b.getAttribute("aria-label") ?? "") && !b.disabled)?.click(), true)`);
    await sleep(600);
    await drawn();
  };
  /** Every strip in the bar pulled to its far end, whichever way the page reads. */
  const pull = async () => {
    await app.run(`(document.querySelectorAll(${J(`${MAIN} > .dlv-bar :is([data-strip], .pdfe-groups, .pdfe-sub)`)}).forEach((e) => { e.scrollLeft = (getComputedStyle(e).direction === "rtl" ? -1 : 1) * e.scrollWidth; }), true)`);
    await sleep(200);
    await drawn();
  };
  /**
   * The edits kept to be put back after a reload, an Office file's (opJournal.ts) and a PDF's (pdfEditSession.ts), put
   * away. A failed save's edit is one: put back and saved again with that save refused too, its file would not close, and
   * stayed open over the next.
   */
  const forgetEdits = () => app.run(`(Object.keys(sessionStorage).filter((k) => /^pill\\.(office|pdf)\\.journal:/.test(k)).forEach((k) => sessionStorage.removeItem(k)), true)`);
  /**
   * Done with a file whose save failed, the app loaded afresh on `to`, where saves are taken again. The file may refuse to
   * close (it asks "Close and drop them?", and browser.mjs answers no), and the reload would then put its edit back: so
   * what is kept of it goes last, right before the reload.
   */
  const letGo = async (to, mode) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
    await sleep(800);
    await forgetEdits();
    await device(to, mode);
  };
  const failed = async () => {
    await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-save.is-error`)}) && !!(${FAILED_WORDS})`, 20_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(500);
    await drawn();
  };
  /**
   * A file of its own edited, and its save refused by the hub: Save failed in the bar, and the line under it with Retry.
   * `kind`: `sheet` (`seedSheet`; on a phone its Undo and Redo in the bar too; `one`: with one revision), `md` or `pdf` (`seedOwn`).
   * `long`: under a name with no space in it (`unbroken`), always so for the last two. The page refuses saves until it is
   * loaded again (`device`, `letGo`). Gives back the file: `{ deliverable, name }`.
   */
  const saveFailed = async ({ kind = "sheet", one = false, long = false } = {}) => {
    if (kind !== "sheet") {
      await seedOwn(app.hub, w, kind, unbroken(kind));
      await app.run(REFUSE_SAVES);
      await open(kind, "own");
      const button = (name) => `[...document.querySelectorAll(${J(`${MAIN} button`)})].find((b) => (b.getAttribute("aria-label") ?? b.textContent.trim()) === ${J(name)} && !b.disabled)`;
      const push = async (name) => {
        await app.until(`!!(${button(name)})`, 20_000);
        await app.run(`(${button(name)}.click(), true)`);
      };
      await push("Edit");
      if (kind === "md") {
        const text = `document.querySelector(${J(`${MAIN} .dla-ed-text`)})`;
        await app.until(`!!${text}`, 10_000);
        await app.run(`(${text}.focus(), ${text}.setSelectionRange(0, 0), true)`);
        await app.send("Input.insertText", { text: "Kickoff moved to Monday.\n\n" });
      } else await push("Turn page right");
      await failed();
      return w.files.own;
    }
    await seedSheet(app.hub, w, { one, ...(long ? { name: unbroken("xlsx") } : {}) });
    await app.run(REFUSE_SAVES);
    await open("sheet");
    // B2: on the screen at every width (a phone held upright shows no more than the first few columns).
    await press(`document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="1:1"]`)})`);
    const cell = `document.querySelector(${J(`${MAIN} .dlv-formula input`)})`;
    await app.until(`!!${cell} && !${cell}.disabled && !${cell}.readOnly`, 8_000);
    await app.run(`(${cell}.focus(), ${cell}.select(), true)`);
    await app.send("Input.insertText", { text: "4321" });
    await key("Enter", "Enter", 13);
    // Only a phone's bar has the file's Undo and Redo: elsewhere they are in its strip.
    if (d.mobile) await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-nav-history`)})`, 20_000);
    await failed();
    return w.files.sheet;
  };
  /** Slides' tool row pulled along: 0 its start, 1 its far end, whichever way the page reads. */
  const slideTools = async (to) => {
    await app.run(`((e) => { e.scrollLeft = (getComputedStyle(e).direction === "rtl" ? -1 : 1) * ${to} * (e.scrollWidth - e.clientWidth); e.dispatchEvent(new Event("scroll")); return true; })(document.querySelector(${J(`${MAIN} .dlv-office-deck .dlv-office-tools`)}))`);
    await sleep(200);
    await drawn();
  };
  const fade = async () => {
    await drawn();
    return app.run(FADE);
  };
  const closeFind = async () => {
    await app.run(`((${field})?.focus(), true)`);
    await key("Escape", "Escape", 27);
    await app.until(`!(${field})`, 8_000);
    await sleep(300);
    await drawn();
  };
  /** A note of the member's own on `kind`'s head, not sent: the tray says it waits. Gives back what takes it away. */
  const waiting = async (kind, body = "Lead with the Gulf numbers.") => {
    const f = w.files[kind];
    const made = cmd(app.hub, "deliverable.note_add", { deliverable: f.deliverable, revision: f.head, selector: { kind: "whole" }, body });
    const note = J(made).match(/"(dnt_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-tray-foot`)})`, 15_000);
    await sleep(400);
    return async () => {
      cmd(app.hub, "deliverable.note_discard", { note });
      await app.until(`!document.querySelector(${J(`${MAIN} .dlv-tray-foot`)})`, 15_000);
    };
  };
  const measure = async (kind) => {
    await drawn();
    return app.run(MEASURE(PAPER[kind] ?? ".dlv-canvas"));
  };
  const lines = async () => {
    await drawn();
    return app.run(LINES);
  };
  const close = async () => {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  };
  /** `w.files.deck`, `w.files.deckProposed` and `w.files.signed` (`seedDecks`), once. */
  const decks = async () => void (w.files.deck || (await seedDecks(app.hub, w)));
  /** `kind` (`md` or `pdf`) as a file of its own under its own name, at its first revision, new each time: open it with `open(kind, "own")`. */
  const fresh = (kind) => seedOwn(app.hub, w, kind, w.files[kind].name);
  return { app, w, decks, fresh, key, turn, device, open, press, find, closeFind, editPdf, pull, saveFailed, forgetEdits, letGo, slideTools, fade, waiting, measure, lines, drawn, close };
}
