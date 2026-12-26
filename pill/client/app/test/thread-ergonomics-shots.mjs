// Pictures of a long thread's ergonomics (Wave N13, waves/active #38323; the scrubber made again, #49480), for looking at
// by eye (the 4-layer UI gate's layer 3): the Turn Scrubber's capsule by the pane's end edge, at rest, hovered, stepped,
// dragged and with its Turn Outline kept open, on a short, a long and a very long thread; the thread's Deliverables and
// files open; and the head with its compact Deliverables and files control. A desktop (1440 by 900), a tablet on its side
// (1194 by 834, a finger), upright (834 by 1194, a finger) and a phone (390 by 844, a finger), in Dark and in Light.
// Each shot is checked: what opened stands where the spec puts it (a popover beside the rail, the drawer beside, over
// or from the foot), nothing cut at the screen's edges or scrolling sideways, a finger's 44px (38px pills), the capsule
// clear of the reading column and the pane's edge by 8px, one size however long the thread, its mark whole and on its middle
// (`checkMark`) and seen as painted (`paintedMark`), named for where the reader is and of how many, no mid-dot and no raw
// id in what is drawn. Each miss is a FAIL line and in manifest.json `fails`, and
// the run exits 1.
//
//   CHROME=… [SHOT_DEVICES=desktop,phone] [SHOT_SCENES=outline] [SHOT_SCALE=2] [SHOT_CLOSE=1] node test/thread-ergonomics-shots.mjs <folder> [png|webp]
//
// Writes <device>-<mode>-<scene>.<ext> (device: desktop-1440x900, desktop-1920x1080 (the Outline alone), tablet-land-1194x834-coarse, tablet-834x1194-coarse,
// phone-390x844-coarse; mode: dark, light) and manifest.json. Scenes: head (nothing open: the capsule at rest where there
// is room), outline (kept open by a press, or from More), assets; on the desktop short (three landmarks, at rest at the
// second), end (at the last),
// short-peek and peek (hovered), step (from the mark onto back: the row it goes to lit), earlier (the list at its top,
// Show earlier over the first row), scrub (dragged, not let go), many (forty
// landmarks, hovered), rtl (right to left, hovered), tile (a computer use preview as a Tile, the capsule given way); on its side with the sidebar
// folded, folded-rest, folded-short, folded-end, folded (the Outline by a tap), folded-scrub and folded-scrub-many (dragged by a finger, the
// second through forty landmarks). In Windows High Contrast: forced and folded-forced, the capsule; outline-forced (every
// device) and folded-outline-forced, the Outline kept open; on the desktop row-forced (the focus on the row before the
// reader's), here-forced (on the reader's), step-forced (the row a step goes to lit, the reader's stepped back), scrub-forced,
// pill-forced and other-forced (the kind chosen focused, and another), assets-forced (the drawer); on the desktop, the tablet
// upright and the phone assets-pill-forced, assets-other-forced and assets-field-forced (its kind chosen focused, another, and
// its search field). The mark focused: mark-forced, the Outline kept open mark-on-forced, and the step back focused,
// arrow-forced; the same under a finger, folded- before each.
// close-forced (the Outline over the pane or from the foot): its Close focused. In a narrow window
// (window-560x900, a mouse) the Outline as a sheet. of-14 and of-40: the eleventh of so many, at rest. Also exports the seeds the browser test uses (`seedLongThread`, `seedPrompts`).

import { mkdirSync, writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { cmd, rows, uploadKept, registerKept } from "./deliverables-seed.mjs";
import { newThread, told, TALL_ASK } from "./deliverables-inline-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Wider than the placement's own slack on either side of a turn (deliverablePlacement.ts). */
const APART_MS = 2_600;

/** A 1x1 picture and the least PDF, kept by the hub as a message's files. */
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const PDF = Buffer.from("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n", "utf8");
/** A 960x600 picture of a made-up window (a title bar, a sidebar, rows): what a computer use hold shows in its preview. */
function framePng(w = 960, h = 600) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    const row = y * (w * 3 + 1);
    for (let x = 0; x < w; x++) {
      let c = [236, 239, 244];
      if (y < 44) c = [214, 218, 226];
      else if (x < 220) c = [226, 230, 237];
      else if ((y - 44) % 64 < 40 && x > 260 && x < 900) c = (y - 44) % 128 < 64 ? [180, 188, 200] : [255, 255, 255];
      raw.set(c, row + 1 + x * 3);
    }
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
/** The frame a computer use hold shows (`POST /__demo/cua-hold`), in base64. */
export const PNG_BASE64 = framePng().toString("base64");

const md = (title, lines) => Buffer.from(`# ${title}\n\n${lines.map((l) => `- ${l}`).join("\n")}\n`, "utf8");

/** Sends `text` with kept files as the member (`thread.send_attached`) and waits for the turn that answers it to end. */
async function toldWith(hub, thread, text, attachments, ms = 120_000) {
  const before = Number(rows(hub, "thread").find((t) => t.id === thread)?.last_seq ?? 0);
  cmd(hub, "thread.send_attached", { thread, text, attachments });
  const end = Date.now() + ms;
  for (;;) {
    const t = rows(hub, "thread").find((x) => x.id === thread);
    if (t && Number(t.last_seq ?? 0) >= before + 4 && !t.turn && t.state !== "running" && t.state !== "queued") return;
    if (Date.now() > end) throw new Error(`not in time: the turn after "${text.slice(0, 40)}"`);
    await sleep(250);
  }
}

/** The prompts of the long thread, oldest first: each one line a landmark's label reads. */
export const PROMPTS = [
  "Plan the harbor launch week: venues, budget and the press kit.",
  "Show me the canvas for launch week traffic",
  "Here are the venue photo and the signed contract.",
  "Draft the run of show for Friday morning.",
  "Check the guest list against the venue's 120 seats.",
  "Tighten the press release to under 300 words.",
  "List what still blocks the launch, owner by owner.",
  "Write the follow-up email for attendees.",
];

/** A thread of its own under a title as a person writes it: one the demo already has by that name would be found instead. */
async function ownThread(hub, project, title) {
  if (rows(hub, "thread").some((t) => t.title === title)) throw new Error(`the demo already has a thread called "${title}"`);
  return newThread(hub, project, title);
}

/**
 * A long thread with every kind of landmark and asset: the member's prompts (one with a photo and a PDF), an agent's
 * charts, table and view (demo/seed.mjs `CANVAS_ASK`), deliverables made between turns (one revised), a tall run of
 * work so the virtual list draws only the turns near the screen, and two open asks after the last turn.
 */
export async function seedLongThread(hub, project) {
  const thread = await ownThread(hub, project, "Harbor launch review");
  await told(hub, thread, PROMPTS[0]);
  await sleep(APART_MS);
  const brief = registerKept(hub, { project, thread, name: "Launch brief.md", mime: "text/markdown", bytes: md("Launch brief", ["Friday 10:00 at Harbor Hall", "Three new screens, one fix", "Press under embargo"]) });
  await sleep(APART_MS);
  await told(hub, thread, PROMPTS[1], 2);
  const photo = uploadKept(hub, "Venue photo.png", "image/png", PNG);
  const contract = uploadKept(hub, "Venue contract.pdf", "application/pdf", PDF);
  await toldWith(hub, thread, PROMPTS[2], [photo, contract]);
  await sleep(APART_MS);
  const budget = registerKept(hub, { project, thread, name: "Budget plan.md", mime: "text/markdown", bytes: md("Budget plan", ["Ads: 4,000", "Events: 2,500", "Swag: 900"]) });
  await sleep(APART_MS);
  await told(hub, thread, PROMPTS[3]);
  await told(hub, thread, TALL_ASK, 120, 240_000);
  for (const p of PROMPTS.slice(4)) await told(hub, thread, p);
  await sleep(APART_MS);
  const show = registerKept(hub, { project, thread, name: "Run of show.md", mime: "text/markdown", bytes: md("Run of show", ["09:30 doors", "10:00 keynote", "10:40 demos"]) });
  await sleep(APART_MS);
  await told(hub, thread, "show me the times");
  const asks = [];
  for (const [title, q] of [
    ["Approve the venue deposit", "Book Harbor Hall for Friday?"],
    ["Which press quote leads?", "Lead with the founder or the customer?"],
  ]) {
    cmd(hub, "ask.raise", { thread, title, context: "The venue holds the date until Friday; the press release goes out Thursday.", blocking: false, parts: [{ id: "q", kind: "choice", question: q, options: [{ id: "a", label: "Yes", consequence: "Goes ahead." }, { id: "b", label: "Not yet", consequence: "Waits a day." }], recommended: "a" }] });
    asks.push(rows(hub, "ask").find((a) => a.title === title)?.id ?? null);
  }
  return { project, thread, brief, budget, show, photo, contract, asks };
}

/** A thread of `count` short prompts and nothing else: a short thread's few landmarks, or a very long one's many. */
export async function seedPrompts(hub, project, title, count) {
  const thread = await ownThread(hub, project, title);
  for (let i = 0; i < count; i++) await told(hub, thread, i < PROMPTS.length ? PROMPTS[(i + 3) % PROMPTS.length] : `${MORE_PROMPTS[i % MORE_PROMPTS.length]}, round ${Math.floor(i / MORE_PROMPTS.length) + 1}`);
  return { project, thread };
}
const MORE_PROMPTS = ["Move the keynote to 10:15", "Swap the second and third demos", "Ask the caterer for a vegan option", "Shorten the welcome note", "Check the projector booking", "Send the volunteers their shifts"];

// ------------------------------------------------------------------------------------------------- the capsule's mark

/** Which landmark of how many the capsule is at, by its name (it draws no number): `{ at, of }`, null while it says neither. */
export const PLACE = `(() => { const m = /^Turn outline, (\\d+) of (\\d+)$/.exec(document.querySelector('.th > .te-rail .te-trg')?.getAttribute('aria-label') ?? ''); return m && { at: Number(m[1]), of: Number(m[2]) }; })()`;

/** The mark as laid out: the reader's turn (`now`) from the capsule's own middle, the lines either side of it (`by`, the
 * one before and the one after), what moves of it, and any word drawn in the capsule. */
export const MARK = `(() => {
  const rail = document.querySelector('.th > .te-rail'), t = rail?.querySelector('.te-trg'), m = t?.querySelector(':scope > .te-rows'), n = m?.querySelector('.te-now');
  if (!rail) return null;
  const moving = t.getAnimations({ subtree: true }).flatMap((a) => a.animationName ? [a.animationName] : []);
  const words = rail.innerText.trim(), marks = t.childElementCount;
  if (!n) return { words, marks, moving, now: null, by: [] };
  const c = rail.getBoundingClientRect(), b = m.getBoundingClientRect(), p = n.getBoundingClientRect();
  const by = ['::before', '::after'].map((e) => { const s = getComputedStyle(m, e); return { w: parseFloat(s.width), h: parseFloat(s.height), dim: Number(s.opacity) }; });
  return { words, marks, moving, way: m.dataset.way ?? null, now: { x: (p.left + p.right - c.left - c.right) / 2, y: (p.top + p.bottom - c.top - c.bottom) / 2, left: p.left, top: p.top, w: p.width, h: p.height }, by, clear: [p.top - b.top - by[0].h, b.bottom - p.bottom - by[1].h] };
})()`;

/** The mark at rest, or what is wrong with it: the reader's turn a pill on the capsule's own middle and on whole pixels, a
 * thinner and shorter line either side at one distance, only the one past the thread's first or last turn dimmed. */
export function checkMark(m, place, coarse) {
  if (!m?.now) return ["no mark in the capsule"];
  const out = [];
  const say = (ok, what) => void (ok || out.push(what));
  const [pill, line, clear] = coarse ? [[12, 4], [8, 1], 4] : [[10, 4], [6, 1], 3];
  const near = (a, b) => Math.abs(a - b) <= 0.05;
  say(m.words === "", `words in the capsule: ${m.words}`);
  say(m.marks === 1, `${m.marks} marks in the capsule, not one`);
  say(near(m.now.w, pill[0]) && near(m.now.h, pill[1]), `the reader's turn ${m.now.w}x${m.now.h}, not ${pill.join("x")}`);
  say(near(m.now.x, 0) && near(m.now.y, 0), `the reader's turn ${m.now.x}, ${m.now.y} off the capsule's middle`);
  say([m.now.left, m.now.top].every((v) => near(v, Math.round(v))), `the reader's turn off the pixels: ${m.now.left}, ${m.now.top}`);
  for (const [i, what] of ["before", "after"].entries()) {
    say(near(m.by[i].w, line[0]) && near(m.by[i].h, line[1]), `the line ${what} ${m.by[i].w}x${m.by[i].h}, not ${line.join("x")}`);
    say(near(m.clear[i], clear), `the line ${what} ${m.clear[i]}px from the reader's turn, not ${clear}`);
    const past = !!place && (i ? place.at >= place.of : place.at <= 1);
    say(m.by[i].dim < 1 === past, `the line ${what} at opacity ${m.by[i].dim}, ${J(place)}`);
    say(m.by[i].dim >= 0.4, `the line ${what} all but gone: ${m.by[i].dim}`);
  }
  return out;
}

/** The mark as painted, from the page's own pixels: each part's contrast on the fill it stands on. What a style says is not
 * always what is painted (forced colours paint a fill the page's own). */
export async function paintedMark(app) {
  const at = await app.run(`(() => { const r = (s) => { const b = document.querySelector('.th > .te-rail ' + s).getBoundingClientRect(); return { left: b.left, top: b.top, w: b.width, h: b.height }; }; return { now: r('.te-now'), mark: r('.te-rows') }; })()`);
  const clip = { x: at.now.left - 2, y: at.mark.top - 1, width: at.now.w + 4, height: at.mark.h + 2 };
  const shot = await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 4 } });
  return app.run(`(async () => {
    const img = await createImageBitmap(new Blob([Uint8Array.from(atob(${J(shot.data)}), (c) => c.charCodeAt(0))], { type: 'image/png' }));
    const pen = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d', { willReadFrequently: true });
    pen.drawImage(img, 0, 0);
    const k = img.width / ${clip.width};
    const light = (x, y) => [...pen.getImageData(Math.floor(x * k), Math.floor(y * k), 1, 1).data].slice(0, 3).map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
    const mid = ${clip.width / 2}, pill = ${at.now.top + at.now.h / 2 - clip.y}, under = light(1, pill);
    const ratio = (y) => { const [a, b] = [light(mid, y), under].sort((p, q) => q - p); return Math.round((a + 0.05) / (b + 0.05) * 100) / 100; };
    return { before: ratio(1.5), now: ratio(pill), after: ratio(${clip.height} - 1.5) };
  })()`);
}

/** The painted mark's misses: every part at `least` to 1 on its fill, the line past an end (dimmed on purpose) at 1.5. */
export function checkPainted(ink, place, least = 3) {
  return Object.entries(ink).flatMap(([part, v]) => {
    const past = !!place && ((part === "before" && place.at <= 1) || (part === "after" && place.at >= place.of));
    const want = past ? 1.5 : least;
    return v >= want ? [] : [`${part} painted at ${v}:1, under ${want}`];
  });
}

// ------------------------------------------------------------------------------------------------- the pictures

/** The page's facts a shot is checked against. */
export const FACTS = `(() => {
  const r = (el) => { if (!el) return null; const b = el.getBoundingClientRect(); return { left: Math.round(b.left), right: Math.round(b.right), top: Math.round(b.top), bottom: Math.round(b.bottom), w: Math.round(b.width), h: Math.round(b.height) }; };
  const th = document.querySelector('.th.pane');
  const msgs = th?.querySelector(':scope > .msgs');
  // The reading column: the messages' content box (app.css pads them by --th-x + 8px each side), the scroll bar left out.
  const col = (() => { if (!msgs) return null; const b = msgs.getBoundingClientRect(); const cs = getComputedStyle(msgs); const left = b.left + msgs.clientLeft + parseFloat(cs.paddingLeft); return { left: Math.round(left), right: Math.round(b.left + msgs.clientLeft + msgs.clientWidth - parseFloat(cs.paddingRight)) }; })();
  const ol = th?.querySelector(':scope > .te-ol');
  const assets = th?.querySelector(':scope > .lnp.te-assets');
  const text = [ol, assets, th?.querySelector(':scope > .te-rail'), th?.querySelector('.thh')].filter(Boolean).map((e) => e.innerText + ' ' + [...e.querySelectorAll('[aria-label],[title]')].map((x) => (x.getAttribute('aria-label') ?? '') + ' ' + (x.getAttribute('title') ?? '')).join(' ')).join(' ');
  const visible = (el) => { const b = el.getBoundingClientRect(); return b.width > 0 && b.height > 0; };
  // A surface's tone and corners, and the theme's ground and panel read through a probe in the pane (itm_01MAES0Y).
  const tone = (v) => { if (!th) return null; const p = document.createElement('i'); p.style.cssText = 'position:absolute;width:0;height:0;background:var(' + v + ')'; th.append(p); const c = getComputedStyle(p).backgroundColor; p.remove(); return c; };
  const surf = (el) => { if (!el) return null; const cs = getComputedStyle(el); return { bg: cs.backgroundColor, r: parseFloat(cs.borderTopLeftRadius) || 0, edge: parseFloat(cs.borderInlineStartWidth) || 0 }; };
  return {
    paper: document.documentElement.dataset.mode === 'paper',
    tones: { ground: tone('--u-ground'), panel: tone('--u-panel') },
    surfOutline: surf(ol), surfAssets: surf(assets),
    buttonR: (() => { const b = th?.querySelector('.thh .te-ab'); return b ? parseFloat(getComputedStyle(b).borderTopLeftRadius) || 0 : null; })(),
    jumpR: (() => { const b = assets && [...assets.querySelectorAll('.te-rj')][0]; return b ? parseFloat(getComputedStyle(b).borderTopLeftRadius) || 0 : null; })(),
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
    vw: innerWidth, vh: innerHeight,
    overflowX: document.documentElement.scrollWidth > innerWidth + 1,
    pane: r(th), lin: th?.dataset.lin ?? null,
    column: col,
    rail: r(th?.querySelector(':scope > .te-rail')),
    // The capsule as drawn (the fill behind it), narrower than its box under a finger; and in it, top to bottom, each part's
    // own fill, a step's with its mark's middle off the fill's.
    ...(() => {
      const rail = th?.querySelector(':scope > .te-rail'); if (!rail) return { drawn: null, fills: [] };
      const px = Math.round, fill = (el) => { const b = el.getBoundingClientRect(), cs = getComputedStyle(el, '::before'), [t, l, w, h] = [cs.top, cs.left, cs.width, cs.height].map(parseFloat); return { left: b.left + l, right: b.left + l + w, top: b.top + t, bottom: b.top + t + h, w, h }; };
      const whole = (o) => Object.fromEntries(Object.entries(o).map(([k, v]) => [k, px(v)]));
      return { drawn: whole(fill(rail)), fills: [...rail.querySelectorAll(':scope > button')].map((b) => { const f = fill(b), i = b.querySelector(':scope > .ic')?.getBoundingClientRect(); return { ...whole(f), ...(i ? { off: [px((i.left + i.right - f.left - f.right) * 5) / 10, px((i.top + i.bottom - f.top - f.bottom) * 5) / 10] } : {}) }; }) };
    })(),
    trigger: r(th?.querySelector(':scope > .te-rail .te-trg')),
    triggerOn: th?.querySelector(':scope > .te-rail .te-trg')?.classList.contains('on') ?? null,
    triggerExpanded: th?.querySelector(':scope > .te-rail .te-trg')?.getAttribute('aria-expanded') ?? null,
    parts: [...(th?.querySelectorAll(':scope > .te-rail > button') ?? [])].map(r),
    place: ${PLACE},
    mark: ${MARK},
    outline: ol ? { ...r(ol), mode: ol.dataset.mode, cut: (() => {
      // Rows cut at either end of the list: more of one in sight than the 8px left over and under them, and not all of it.
      const l = ol.querySelector('.te-ol-list').getBoundingClientRect();
      return [...ol.querySelectorAll('.te-row, .te-earlier')].flatMap((x) => { const b = x.getBoundingClientRect(), seen = Math.min(b.bottom, l.bottom) - Math.max(b.top, l.top); return seen > 8.5 && seen < b.height - 0.5 ? [Math.round(seen * 10) / 10] : []; });
    })(), grid: (() => {
      // Where what is read starts and ends, from the Outline's own start and end edges (right to left turned round), inside
      // the frame High Contrast draws round it: the words' column by its box (cut words run on past it), Show earlier's
      // arrow by its stroke (its use's box is in the svg's own pixels, the line's width in the symbol's 24), the rest as
      // drawn.
      const b = ol.getBoundingClientRect(), left = b.left + ol.clientLeft, o = { left, right: left + ol.clientWidth }, rtl = getComputedStyle(ol).direction === 'rtl';
      const at = (el) => { if (!el) return null; let b; if (el.matches('.te-rn')) b = el.getBoundingClientRect(); else if (el instanceof SVGElement) { b = el.getBoundingClientRect(); if (el.closest('.te-earlier')) { const k = b.width / 24, g = (el.querySelector('use') ?? el).getBBox(), w = parseFloat(getComputedStyle(el).strokeWidth) / 2; b = { left: b.left + g.x - w * k, right: b.right - g.x + w * k }; } } else { const g = document.createRange(); g.selectNodeContents(el); b = g.getBoundingClientRect(); } const x = (v) => Math.round(v * 10) / 10; return rtl ? { s: x(o.right - b.right), e: x(b.left - o.left) } : { s: x(b.left - o.left), e: x(o.right - b.right) }; };
      const all = (sel) => [...ol.querySelectorAll(sel)].filter(visible).map(at);
      const seg = [...ol.querySelectorAll('.te-seg > .te-pill')];
      return {
        title: at(ol.querySelector('.te-t'))?.s ?? null, first: at(seg[0]?.firstElementChild)?.s ?? null, nos: [...new Set(all('.te-no').map((x) => x.s))], arrow: at(ol.querySelector('.te-earlier > .te-ri'))?.s ?? null,
        words: [...new Set(all('.te-rn').map((x) => x.s))], run: [...new Set(all('.te-row[data-kind="prompt"] > .te-rn').map((x) => x.e))],
        head: (() => { const y = (el) => { if (!el) return null; const m = document.createElement('span'); m.style.cssText = 'display:inline-block;width:0;height:0'; el.append(m); const v = m.getBoundingClientRect().bottom; m.remove(); return v; }; const t = y(ol.querySelector('.te-t')), k = y(ol.querySelector('.te-kh')); return t === null || k === null ? null : Math.round((k - t) * 10) / 10; })(),
        keys: at(ol.querySelector('.te-kh'))?.e ?? null, close: at(ol.querySelector('.te-x > svg'))?.e ?? null, last: at(seg.at(-1)?.lastElementChild)?.e ?? null, marks: [...new Set(all('.te-mk > .te-ri').map((x) => x.e))],
        between: seg.slice(1).map((p, i) => Math.round((rtl ? seg[i].getBoundingClientRect().left - p.getBoundingClientRect().right : p.getBoundingClientRect().left - seg[i].getBoundingClientRect().right) * 10) / 10),
        base: [...ol.querySelectorAll('.te-row')].filter(visible).slice(0, 14).map((r) => { const y = (el) => { const m = document.createElement('span'); m.style.cssText = 'display:inline-block;width:0;height:0'; el.append(m); const v = m.getBoundingClientRect().bottom; m.remove(); return v; }; return Math.round((y(r.querySelector('.te-no')) - y(r.querySelector('.te-rn'))) * 10) / 10; }).filter((v) => Math.abs(v) > 0.2).length,
      };
    })(), rows: [...ol.querySelectorAll('.te-row')].filter(visible).map((x) => Math.round(x.getBoundingClientRect().height)), here: (() => { const h = ol.querySelector('.te-here'), c = ol.querySelector(ol.dataset.scrub !== undefined ? '.te-row[data-lit]' : '.te-row[aria-current=location]'); return h && c ? Math.round(h.getBoundingClientRect().top + h.getBoundingClientRect().height / 2 - c.getBoundingClientRect().top - c.getBoundingClientRect().height / 2) : null; })(), lit: ol.querySelector('.te-row[data-lit] .te-no')?.textContent ?? null, current: !!ol.querySelector('.te-row[aria-current=location]'), pills: [...ol.querySelectorAll('.te-pill')].map((x) => Math.round(x.getBoundingClientRect().height)), stripX: (() => { const s = ol.querySelector('.te-fl'); return s ? s.scrollWidth - s.clientWidth : 0; })(), strip: (() => { const s = ol.querySelector('.te-fl'); return s ? { client: s.clientWidth, scroll: s.scrollWidth, mask: getComputedStyle(s).maskImage } : null; })(), labels: [...ol.querySelectorAll('.te-pill')].map((x) => x.innerText.replace(/\\s+/g, ' ').trim()), curGap: (() => { const l = ol.querySelector('.te-ol-list'); const c = ol.querySelector('.te-row[aria-current=location]'); return l && c ? Math.round(l.getBoundingClientRect().bottom - c.getBoundingClientRect().bottom) : null; })(), scrim: !!th.querySelector(':scope > .te-ol-scrim'), list: (() => { const l = ol.querySelector('.te-ol-list'); return l ? { top: Math.round(l.scrollTop), past: l.scrollHeight - l.clientHeight, above: l.hasAttribute('data-above'), below: l.hasAttribute('data-below') } : null; })() } : null,
    assets: assets ? { ...r(assets), mode: assets.dataset.mode, rows: [...assets.querySelectorAll('.te-rb')].filter(visible).map((x) => Math.round(x.getBoundingClientRect().height)), jumps: [...assets.querySelectorAll('.te-rj')].filter(visible).map((x) => [Math.round(x.getBoundingClientRect().width), Math.round(x.getBoundingClientRect().height)]), pills: [...assets.querySelectorAll('.te-pill')].map((x) => Math.round(x.getBoundingClientRect().height)), stripY: (() => { const s = assets.querySelector('.te-fl'); return s ? s.scrollHeight - s.clientHeight : 0; })(), close: r(assets.querySelector('.te-x')), field: !!assets.querySelector('.te-q'), scrim: !!th.querySelector(':scope > .te-scrim') } : null,
    tile: (() => { const t = th?.querySelector('.cua-pv'); return t ? { ...r(t), form: t.dataset.form } : null; })(),
    button: r(th?.querySelector('.thh .te-ab')),
    buttonLabel: th?.querySelector('.thh .te-ab')?.getAttribute('aria-label') ?? null,
    head: [...(th?.querySelectorAll('.thh > :is(button, [role=button]):not(.bk)') ?? [])].filter(visible).map((b) => ({ label: b.getAttribute('aria-label'), ...r(b) })),
    title: r(th?.querySelector('.thh .who')),
    midDot: text.includes('\\u00b7'),
    rawId: (text.match(/\\b(del|ask|att|thr|itm)_[0-9A-HJKMNP-TV-Z]{26}\\b/) ?? [null])[0],
  };
})()`;

const overlap = (a, b) => !!a && !!b && a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;

/** What a shot must show: each miss a line. */
export function checkShot(f, device, scene) {
  const out = [];
  const coarse = device.touch;
  const tap = coarse ? 44 : 24;
  if (f.overflowX) out.push("the page scrolls sideways");
  if (f.midDot) out.push("a mid-dot in what is drawn");
  if (f.rawId) out.push(`a raw id in what is drawn: ${f.rawId}`);
  if (!f.button && !f.bare) out.push("no Deliverables and files control in the head");
  else if (f.button) {
    if (coarse && (f.button.w < 44 || f.button.h < 44)) out.push(`the head's control under 44px: ${f.button.w}x${f.button.h}`);
    if (!/^Deliverables and files, \d+$/.test(f.buttonLabel ?? "")) out.push(`the control's name: ${f.buttonLabel}`);
    if (f.button.left < 0 || f.button.right > f.vw) out.push("the head's control cut at the screen's edge");
  }
  // Pill geometry: the head's control round (#49627 follow-up, itm_01MAES0Y).
  if (f.button && f.buttonR !== null && f.buttonR < f.button.h / 2) out.push(`the head's control corners ${f.buttonR}px, not round`);
  for (let i = 0; i < f.head.length; i++) for (let k = i + 1; k < f.head.length; k++) if (overlap(f.head[i], f.head[k])) out.push(`head tools overlap: ${f.head[i].label} x ${f.head[k].label}`);
  if (f.title && f.title.w < 40) out.push(`the title has ${f.title.w}px`);
  // The rail stands where the pane (the side region's 320px left out) holds a 768px column and its gutters: 880px,
  // 896px under a finger (turnScrubberModel.ts `railShown`); never on a phone.
  const side = f.assets && f.assets.mode === "beside" ? 320 : 0;
  const railExpected = !device.mobile && !!f.pane && f.pane.w - side >= (coarse ? 896 : 880);
  if (device.rail === true && !f.rail && !side) out.push("no rail in the end gutter");
  if (railExpected && !f.rail) out.push("no rail in the end gutter");
  if (!railExpected && f.rail) out.push("a rail where the gutter has no room");
  if (device.rail === false && f.rail) out.push("a rail on a narrow pane");
  if (f.rail) {
    if (f.parts.length !== 3) out.push(`${f.parts.length} parts in the capsule, not back, the mark and on`);
    for (const p of f.parts) if (p.w < tap || p.h < tap) out.push(`a part of the capsule ${p.w}x${p.h}, under ${tap}px`);
    const size = coarse ? [44, 132] : [28, 76];
    if (f.rail.w !== size[0] || f.rail.h !== size[1]) out.push(`the capsule's box ${f.rail.w}x${f.rail.h}, not ${size.join("x")}: one size however long the thread`);
    const look = coarse ? [22, 72] : [18, 56];
    if (f.drawn.w !== look[0] || f.drawn.h !== look[1]) out.push(`the capsule drawn ${f.drawn.w}x${f.drawn.h}, not ${look.join("x")}`);
    if (f.drawn.left - f.rail.left !== f.rail.right - f.drawn.right || f.drawn.top - f.rail.top !== f.rail.bottom - f.drawn.bottom) out.push(`the capsule off its box's middle: ${J({ drawn: f.drawn, box: f.rail })}`);
    for (const p of f.fills) {
      if (p.left < f.drawn.left + 2 || p.right > f.drawn.right - 2 || p.top < f.drawn.top + 2 || p.bottom > f.drawn.bottom - 2) out.push(`a part's fill within 2px of the capsule's edge: ${J(p)}`);
      if (p.off && p.off.some((d) => Math.abs(d) > 0.5)) out.push(`a step's mark ${p.off.join(", ")}px off its fill's middle`);
    }
    for (let i = 1; i < f.fills.length; i++) if (f.fills[i].top < f.fills[i - 1].bottom) out.push(`two parts' fills overlap: ${J(f.fills)}`);
    if (f.outline?.mode === "pop" && Math.abs(f.drawn.left - f.outline.right - 8) > 1) out.push(`the Outline ${f.drawn.left - f.outline.right}px from the capsule, not 8`);
    if (f.column && f.rail.left < f.column.right + 8) out.push(`the rail within 8px of the reading column (${f.rail.left} vs ${f.column.right})`);
    const end = f.assets && f.assets.mode === "beside" ? f.assets.left : f.pane.right;
    if (f.rail.right > end - 8) out.push(`the rail within 8px of the pane's edge (${f.rail.right} vs ${end})`);
    if (!f.place || !(f.place.at >= 1) || !(f.place.of >= f.place.at)) out.push(`the capsule does not say where the reader is: ${J(f.place)}`);
    out.push(...checkMark(f.mark, f.place, coarse));
  }
  if (scene === "outline") {
    if (!f.outline) out.push("the Turn Outline did not open");
    else {
      const want = device.mobile ? "sheet" : f.rail ? "pop" : "over";
      if (f.outline.mode !== want) out.push(`the Outline ${f.outline.mode}, not ${want}`);
      if (f.outline.left < 0 || f.outline.right > f.vw + 1 || f.outline.top < 0 || f.outline.bottom > f.vh + 1) out.push(`the Outline cut at the screen's edge: ${J(f.outline)}`);
      if (f.outline.rows.length < 3) out.push(`${f.outline.rows.length} rows in the Outline`);
      if (coarse && f.outline.rows.some((h) => h < 44)) out.push(`Outline rows under 44px: ${J(f.outline.rows)}`);
      if (coarse && f.outline.pills.some((h) => h < 38)) out.push(`Outline pills under 38px: ${J(f.outline.pills)}`);
      if (!f.outline.current) out.push("no row marked where the reader is");
      else if (f.outline.here === null || Math.abs(f.outline.here) > 1) out.push(`the mark ${f.outline.here}px off its row`);
      if (f.outline.mode === "pop" && f.outline.cut.length) out.push(`rows of the Outline cut at its list's ends: ${J(f.outline.cut)}px of each in sight`);
      if (f.outline.mode === "pop" && f.column && f.outline.left < f.column.left) out.push("the popover past the reading column's start");
      if (f.outline.mode === "sheet" && Math.abs(f.outline.bottom - f.vh) > 1) out.push(`the sheet ends ${f.outline.bottom}, not at the screen's foot ${f.vh}`);
      if (f.outline.mode !== "pop" && !f.outline.scrim) out.push("no scrim under the Outline");
      // Every kind and its count in one row: beside the rail, and over the pane or from the foot wherever the Outline has
      // its full width (352px, 384px under a finger; itm_01MAE6DC).
      if ((f.outline.mode === "pop" || f.outline.w >= (coarse ? 384 : 352)) && f.outline.stripX > 0) out.push(`the Outline's filter cut by ${f.outline.stripX}px: every kind in one row`);
      if (f.outline.mode !== "pop") out.push(...checkSurface("the Outline", f.surfOutline, f.outline.mode, f));
      // The reader's row kept off the list's foot, beside the rail and from the foot (#49627).
      if ((f.outline.mode === "pop" || f.outline.mode === "sheet") && f.outline.curGap !== null && f.outline.curGap < 8) out.push(`the reader's row ${f.outline.curGap}px from the list's foot, under 8`);
    }
  }
  if (scene === "assets") {
    if (!f.assets) out.push("Deliverables and files did not open");
    else {
      const want = device.mobile ? "sheet" : f.pane && f.pane.w >= 900 ? "beside" : "over";
      if (f.assets.mode !== want) out.push(`the drawer ${f.assets.mode}, not ${want}`);
      if (f.assets.mode === "beside" && f.lin !== "beside") out.push("the pane did not make room beside it");
      if (f.assets.left < 0 || f.assets.right > f.vw + 1 || f.assets.bottom > f.vh + 1) out.push(`the drawer cut at the screen's edge: ${J(f.assets)}`);
      if (f.assets.rows.length < 6) out.push(`${f.assets.rows.length} rows in the drawer`);
      if (coarse && f.assets.rows.some((h) => h < 44)) out.push(`drawer rows under 44px: ${J(f.assets.rows)}`);
      if (coarse && f.assets.jumps.some(([w, h]) => w < 44 || h < 44)) out.push(`Jump to turn under 44px: ${J(f.assets.jumps)}`);
      if (coarse && f.assets.pills.some((h) => h < 38)) out.push(`drawer pills under 38px: ${J(f.assets.pills)}`);
      if (coarse && f.assets.close && (f.assets.close.w < 44 || f.assets.close.h < 44)) out.push("the drawer's Close under 44px");
      if (f.assets.stripY > 0) out.push(`the filter strip scrolls up and down by ${f.assets.stripY}px`);
      if (f.assets.mode !== "beside" && !f.assets.scrim) out.push("no scrim under the drawer");
      if (f.assets.mode === "sheet" && Math.abs(f.assets.bottom - f.vh) > 1) out.push(`the sheet ends ${f.assets.bottom}, not at the screen's foot ${f.vh}`);
      if (f.assets.mode !== "beside") out.push(...checkSurface("the drawer", f.surfAssets, f.assets.mode, f));
      // Lifted, the drawer drops the side region's 1px edge; beside the pane it keeps it (#52092).
      if (f.surfAssets && f.assets.mode !== "beside" && f.surfAssets.edge !== 0) out.push(`the drawer ${f.assets.mode} keeps a ${f.surfAssets.edge}px edge`);
      if (f.surfAssets && f.assets.mode === "beside" && f.surfAssets.edge !== 1) out.push(`the drawer beside has a ${f.surfAssets.edge}px edge, not 1px`);
      if (f.jumpR !== null && f.assets.jumps.length && f.jumpR < f.assets.jumps[0][1] / 2) out.push(`Jump to turn corners ${f.jumpR}px, not round`);
    }
  }
  return out;
}

/** The ends of the Outline's list (#50942): each says whether it has more past it. On a computer the long thread's rows all
 * fit, none cut; the forty turns, opened in their middle, have more past both ends. */
export function checkEnds(f, device, scene) {
  const l = f.outline?.list;
  if (!l) return [];
  const out = [];
  if (l.above !== l.top > 1 || l.below !== l.top < l.past - 1) out.push(`the list's ends do not say what is past them: ${J(l)}`);
  if (device.name.startsWith("desktop") && ["peek", "step", "earlier", "outline"].includes(scene) && l.past > 0) out.push(`the long thread's Outline cut by ${l.past}px`);
  if (scene === "many" && !(l.above && l.below)) out.push(`forty turns opened in their middle: ${J(l)}`);
  return out;
}

/** Over the pane and from the foot: Dark lifts the surface to its panel off the dimmed page, Light keeps its ground; a
 *  sheet's top corners are the kit's 20px (itm_01MAES0Y). */
function checkSurface(what, s, mode, f) {
  const out = [];
  if (!s) return [`${what}: no surface read`];
  const want = f.paper ? f.tones.ground : f.tones.panel;
  if (want && s.bg !== want) out.push(`${what} ${mode} in ${s.bg}, not ${f.paper ? "the ground" : "the panel"} ${want}`);
  if (mode === "sheet" && Math.abs(s.r - 20) > 0.5) out.push(`${what}'s sheet corners ${s.r}px, not the kit's 20px`);
  return out;
}

/** The Outline's one grid: what is read starts 20px in and ends 20px in, the words on a line of their own after the
 * numbers' column and a prompt's on to the end, the filter's kinds evenly apart, each number on its words' baseline and the
 * keys on the title's. */
export function checkGrid(f) {
  const g = f.outline?.grid;
  if (!g) return [];
  const out = [];
  const on = (what, got, want) => { for (const v of [got].flat()) if (v !== null && Math.abs(v - want) > 1) out.push(`${what} ${v}px in, not ${want}`); };
  on("the title starts", g.title, 20);
  on("the filter's first word starts", g.first, 20);
  on("a number starts", g.nos, 20);
  on("Show earlier's arrow starts", g.arrow, 20);
  if (g.words.length > 1) out.push(`the words start on ${g.words.length} lines: ${J(g.words)}`);
  on("a prompt's words may run", g.run, 20);
  on("the keys end", g.keys, 20);
  on("Close's glyph ends", g.close, 20);
  on("the filter's last count ends", g.last, 20);
  on("a mark ends", g.marks, 20);
  if (g.between.length && Math.max(...g.between) - Math.min(...g.between) > 1) out.push(`the filter's kinds unevenly apart: ${J(g.between)}`);
  if (g.base) out.push(`${g.base} numbers off their words' baseline`);
  if (g.head !== null && Math.abs(g.head) > 0.5) out.push(`the keys ${g.head}px off the title's baseline`);
  return out;
}

/** The folded-rest shot (#44531 M3): the capsule a finger is shown at rest, so nothing opened: it stands with its mark,
 * the Turn Outline closed, the mark neither on nor expanded. */
export function checkRest(f) {
  const out = [];
  if (!f.rail) out.push("no rail in the end gutter at rest");
  if (!f.trigger) out.push("no mark on the rail at rest");
  if (f.outline != null) out.push(`the Turn Outline open at rest (${f.outline.mode})`);
  if (f.triggerOn !== false) out.push(`the mark at rest is ${f.triggerOn === true ? "on" : "missing"}`);
  if (f.triggerExpanded !== "false") out.push(`the mark at rest is aria-expanded=${f.triggerExpanded}`);
  return out;
}

/** Right to left: the capsule at the pane's own end (its left), clear of the column, the Outline at its inline start. */
export function checkRtl(f) {
  const out = [];
  if (!f.rail || !f.outline) return [`no ${f.rail ? "Outline" : "capsule"}`];
  if (f.rail.left < f.pane.left + 8 || f.rail.right > f.column.left - 8) out.push(`the capsule ${J(f.rail)} not in the end gutter, ${f.pane.left} to ${f.column.left}`);
  if (Math.abs(f.outline.left - f.drawn.right - 8) > 1) out.push(`the Outline ${f.outline.left}, not 8px from the capsule's ${f.drawn.right}`);
  if (f.overflowX) out.push("the page scrolls sideways");
  if (f.outline.strip && f.outline.strip.mask !== "none" && f.outline.strip.mask !== "") out.push("a fade over the filter's last count");
  return out;
}

/** The Tile shot: the preview stands as a Tile, the rail gone from the gutter it holds, nothing sideways. */
export function checkTile(f) {
  const out = [];
  if (!f.tile) out.push("no Tile");
  else if (f.tile.form !== "tile") out.push(`the preview is ${f.tile.form}, not a Tile`);
  if (f.rail) out.push("the rail stands in the Tile's gutter");
  if (f.overflowX) out.push("the page scrolls sideways");
  if (f.midDot) out.push("a mid-dot in what is drawn");
  if (f.rawId) out.push(`a raw id in what is drawn: ${f.rawId}`);
  return out;
}

export const DEVICES = [
  { name: "desktop-1440x900", width: 1440, height: 900, touch: false, mobile: false, rail: true, outline: "pop", assets: "beside" },
  // Full HD: the Turn Outline's filter, every kind and its count in one row (itm_01MAE6DC), and the 768 column with room
  // for a computer use preview's Tile in its end gutter (TILE_PANE, 1264px of pane); only those two scenes here (the head
  // and drawer are the 1440 desktop's).
  { name: "desktop-1920x1080", width: 1920, height: 1080, touch: false, mobile: false, rail: true, outline: "pop", assets: "beside", only: ["outline", "tile"] },
  // On its side the sidebar stands beside the pane (863px of it): the rail, the Outline and the drawer by the pane's own
  // width (`auto`), as on any host under 900px.
  { name: "tablet-land-1194x834-coarse", width: 1194, height: 834, touch: true, mobile: false, rail: "auto", outline: "auto", assets: "auto" },
  { name: "tablet-834x1194-coarse", width: 834, height: 1194, touch: true, mobile: false, rail: false, outline: "over", assets: "over" },
  { name: "phone-390x844-coarse", width: 390, height: 844, touch: true, mobile: true, rail: false, outline: "sheet", assets: "sheet" },
  // A narrow window on a computer: a phone's frame under a mouse (`window`: no phone's own viewport), the Outline alone.
  { name: "window-560x900", width: 560, height: 900, touch: false, mobile: true, window: true, rail: false, outline: "sheet", assets: "sheet", only: ["outline", "outline-forced", "close-forced"] },
];

/** What each High Contrast scene opens: the plain scene of the same name (one with a `FOCUS`: that, then the focus moved). */
const MARKED = ["mark-forced", "mark-on-forced", "arrow-forced"];
const DRAWER = ["assets-pill-forced", "assets-other-forced", "assets-field-forced"];
const FORCED = {
  "outline-forced": "outline", "folded-outline-forced": "folded", "row-forced": "outline", "here-forced": "outline", "pill-forced": "outline", "other-forced": "outline", "step-forced": "step", "scrub-forced": "scrub", "assets-forced": "assets",
  "close-forced": "outline", ...Object.fromEntries(DRAWER.map((s) => [s, "assets"])),
  ...Object.fromEntries(MARKED.flatMap((s) => [[s, s.includes("-on-") ? "outline" : "head"], [`folded-${s}`, s.includes("-on-") ? "folded" : "folded-rest"]])),
};
/** What a High Contrast scene puts the focus on, as the keys would: an element, in the page. */
const FOCUS = {
  "row-forced": `(() => { const rows = [...document.querySelectorAll('.th > .te-ol .te-row')]; return rows[rows.findIndex((r) => r.matches('[aria-current=location]')) - 1]; })()`,
  "here-forced": `document.querySelector('.th > .te-ol .te-row[aria-current=location]')`,
  "other-forced": `document.querySelector('.th > .te-ol .te-pill[aria-pressed=false]')`,
  "pill-forced": `document.querySelector('.th > .te-ol .te-pill[aria-pressed=true]')`,
  "close-forced": `document.querySelector('.th > .te-ol .te-x')`,
  "assets-pill-forced": `document.querySelector('.th > .te-assets .te-pill[aria-pressed=true]')`,
  "assets-other-forced": `document.querySelector('.th > .te-assets .te-pill[aria-pressed=false]')`,
  "assets-field-forced": `document.querySelector('.th > .te-assets .te-q')`,
  ...Object.fromEntries(MARKED.flatMap((s) => [s, `folded-${s}`]).map((s) => [s, `document.querySelector('.th > .te-rail ${s.endsWith("arrow-forced") ? ".te-step[data-dir=back]" : ".te-trg"}')`])),
};

/** Ctrl+↑ / Ctrl+↓ off a Mac (the browser here runs on Linux): the hop's keys, sent as a keyboard would. */
export async function hop(app, dir) {
  const key = dir < 0 ? "ArrowUp" : "ArrowDown";
  const code = dir < 0 ? 38 : 40;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code: key, windowsVirtualKeyCode: code, modifiers: 2 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code: key, windowsVirtualKeyCode: code, modifiers: 2 });
}

async function main() {
  // The stand-in node says it runs computer use (the Tile scene's hold), set before the demo starts.
  process.env.PILL_STAND_IN_CUA = "1";
  const { openApp } = await import("./browser.mjs");
  const out = resolve(process.argv[2] ?? "thread-ergonomics-shots");
  const format = process.argv[3] === "webp" ? "webp" : "png";
  mkdirSync(out, { recursive: true });
  const only = (process.env.SHOT_DEVICES ?? "").split(",").filter(Boolean);
  const devices = only.length ? DEVICES.filter((d) => only.some((o) => d.name.startsWith(o))) : DEVICES;
  const onlyScenes = (process.env.SHOT_SCENES ?? "").split(",").filter(Boolean);
  const scenes = ["head", "outline", "assets"].filter((s) => !onlyScenes.length || onlyScenes.includes(s));
  const manifest = [];
  const fails = [];
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: Number(process.env.SHOT_SCALE) || 1 });
  await app.listen();
  try {
    const project = app.world.projects[0];
    const w = await seedLongThread(app.hub, project);
    const wants = (s) => !onlyScenes.length || onlyScenes.includes(s);
    const short = wants("short") || wants("short-peek") || wants("folded-short") ? await seedPrompts(app.hub, project, "Press outreach", 3) : null;
    const many = wants("many") || wants("folded-scrub-many") || wants("of-40") || wants("folded-of-40") ? await seedPrompts(app.hub, project, "Launch desk", 40) : null;
    const fourteen = wants("of-14") || wants("folded-of-14") ? await seedPrompts(app.hub, project, "Site visit", 14) : null;
    console.log(`seeded ${J({ ...w, short: short?.thread, many: many?.thread, fourteen: fourteen?.thread })}`);
    const menuOpen = `document.querySelector('[data-slot=menu-content]:popover-open')`;
    const cuaHold = async (body) => {
      const r = await fetch(`http://127.0.0.1:${app.port}/__demo/cua-hold`, { method: "POST", body: J(body) });
      const out = await r.json().catch(() => ({}));
      if (!out.ok) console.log(`cua hold refused: ${J(out).slice(0, 200)}`);
    };
    const reload = async () => {
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
    };
    const openThread = async (thread, up) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`!!document.querySelector('.th .msgs > article.ag')${thread === w.thread ? " && !!document.querySelector('.thh .te-ab')" : ""}`, 30_000);
      await sleep(1_500);
      // Mid-thread: three landmarks up from the end, so the rail marks a place and the turns around it are varied.
      await app.run(`(document.activeElement?.blur?.(), true)`);
      for (let i = 0; i < up; i++) {
        await hop(app, -1);
        await sleep(450);
      }
      await sleep(1_700);
    };
    /** Up the thread by the keys to the landmark `n` of `of`, as the capsule's name says them: a long thread opens with its last turns
     * alone (20 or more), so it passes `n` once before the earlier ones are read in and counted. */
    const hopTo = async (n, of) => {
      const said = () => app.run(PLACE).then((p) => (p ? `${p.at}/${p.of}` : null));
      for (let i = 0; i < 70 && (await said()) !== `${n}/${of}`; i++) {
        await hop(app, -1);
        await sleep(450);
      }
      await sleep(1_700);
      const now = await said();
      return now === `${n}/${of}` ? null : `the capsule at ${now}, not ${n}/${of}`;
    };
    const mouse = (type, x, y, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    const partAt = (sel) => app.run(`(() => { const b = document.querySelector('.th > .te-rail ${sel}').getBoundingClientRect(); return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) }; })()`);
    /** Pressed as a person does, by a finger or a mouse (a scripted click leaves the keys' focus fill behind). */
    const pressOn = async (find, touch) => {
      const at = await app.run(`(() => { const b = (${find}).getBoundingClientRect(); return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) }; })()`);
      if (touch) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        return;
      }
      await mouse("mouseMoved", at.x, at.y);
      await mouse("mousePressed", at.x, at.y, { button: "left", buttons: 1, clickCount: 1 });
      await mouse("mouseReleased", at.x, at.y, { button: "left", clickCount: 1 });
    };
    for (const device of devices) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile && !device.window });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      for (const mode of ["dark", "light"]) {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        // On its side, the sidebar folded too: the pane's whole width, the rail's 44px trigger in its gutter.
        const own = [
          ...scenes,
          // Nothing opened (the capsule a finger is shown, at rest), a tap on its mark, and a finger's drag.
          ...(device.name.startsWith("tablet-land") ? ["folded-rest", "folded-short", "folded-end", "folded", "folded-scrub", "folded-of-14", "folded-of-40", "folded-scrub-many", "folded-forced", "folded-outline-forced", ...MARKED.map((s) => `folded-${s}`)].filter(wants) : []),
          ...(device.name.startsWith("tablet-land") || device.width >= 1920 ? [] : ["outline-forced"].filter(wants)),
          ...(device.rail === false ? ["close-forced", ...DRAWER].filter(wants) : []),
          // The tile: a computer use preview in its Tile form beside the column (P1-1), the sidebar folded, the pane wide
          // enough (1264px beside the 768 column; shot at Full HD).
          ...(device.name.startsWith("desktop") ? ["short", "short-peek", "end", "peek", "step", "earlier", "scrub", "many", "rtl", "of-14", "of-40", "forced", "row-forced", "here-forced", "step-forced", "scrub-forced", "pill-forced", "other-forced", "assets-forced", ...DRAWER, ...MARKED].filter(wants) : []),
          ...(device.name.startsWith("desktop") && device.width >= 1920 ? ["tile"].filter(wants) : []),
        ];
        // A device's `only`: its scenes alone (the others are another device's).
        for (const scene of own.filter((s) => !device.only || device.only.includes(s))) {
          await app.run(`(${scene.startsWith("folded") || scene === "tile" ? `localStorage.setItem("pill.sidebar.collapsed.v1", "1")` : `localStorage.removeItem("pill.sidebar.collapsed.v1")`}, true)`);
          if (scene === "tile") await cuaHold({ thread: w.thread, png_base64: PNG_BASE64, width: 960, height: 600, every_ms: 500 });
          if (!device.touch) await mouse("mouseMoved", 4, 4);
          await reload();
          let missing = null;
          let after = null;
          const does = FORCED[scene] ?? scene;
          try {
            const on = scene.includes("short") ? short.thread : scene.endsWith("many") || scene.endsWith("of-40") ? many.thread : scene.endsWith("of-14") ? fourteen.thread : w.thread;
            await openThread(on, scene.includes("short") ? 2 : scene.endsWith("many") ? 14 : /of-(14|40)$|end$/.test(scene) ? 0 : 3);
            // The same mark however long the thread: 11 of 14 and 11 of 40.
            if (/of-(14|40)$/.test(scene)) missing = await hopTo(11, scene.slice(-2));
            // Windows High Contrast, as the browser stands in for it, its own light and dark.
            if (scene.endsWith("forced")) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: mode }] });
            if (scene === "rtl") await app.run(`(document.documentElement.dir = "rtl", true)`).then(() => sleep(600));
            if (["peek", "short-peek", "many", "step", "earlier", "rtl"].includes(does)) {
              const at = await partAt(".te-trg");
              await mouse("mouseMoved", at.x, at.y);
              missing = await app.until(`!!document.querySelector('.th > .te-ol')`, 5_000).then(() => null, () => "a hover never opened the Outline");
              // Only the mark opens it: from it onto back, which lights the row it goes to.
              if (!missing && does === "step") {
                const back = await partAt('.te-step[data-dir="back"]');
                await mouse("mouseMoved", back.x, back.y);
                missing = await app.until(`!!document.querySelector('.th > .te-ol .te-row[data-lit]')`, 2_000).then(() => null, () => "no row lit where a step back goes");
              }
              // The list at its top: Show earlier over the first row.
              if (!missing && does === "earlier") {
                await sleep(300);
                missing = await app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'); l.scrollTop = 0; return l.querySelector('.te-earlier')?.textContent.trim() === 'Show earlier' ? null : 'no Show earlier over the first row'; })()`);
              }
            } else if (does === "scrub" || does.startsWith("folded-scrub")) {
              const at = await partAt(".te-trg");
              const touch = (type, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: at.x, y }] });
              if (device.touch) await touch("touchStart", at.y);
              else {
                await mouse("mouseMoved", at.x, at.y);
                await mouse("mousePressed", at.x, at.y, { button: "left", buttons: 1, clickCount: 1 });
              }
              for (const dy of [-8, -24, -40, -58]) {
                if (device.touch) await touch("touchMove", at.y + dy);
                else await mouse("mouseMoved", at.x, at.y + dy, { button: "left", buttons: 1 });
                await sleep(60);
              }
              missing = await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]') && !!document.querySelector('.th > .te-ol .te-row[data-lit]')`, 3_000).then(() => null, () => "no row under the drag");
              after = () => (device.touch ? touch("touchEnd") : mouse("mouseReleased", at.x, at.y - 58, { button: "left", clickCount: 1 }));
            } else if (does === "outline" || does === "folded") {
              if (await app.run(`!!document.querySelector('.th > .te-rail .te-trg')`)) await pressOn(`document.querySelector('.th > .te-rail .te-trg')`, device.touch);
              else {
                await pressOn(`document.querySelector('.thh [aria-label=More]')`, device.touch);
                await app.until(`!!${menuOpen}`, 5_000);
                await sleep(400);
                await pressOn(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline'))`, device.touch);
              }
              missing = await app.until(`!!document.querySelector('.th > .te-ol')`, 5_000).then(() => null, () => "the Outline never opened");
            } else if (scene === "tile") {
              missing = await app.until(`document.querySelector('.th.pane .cua-pv')?.dataset.form === 'tile'`, 30_000).then(() => null, () => "no Tile");
            } else if (does === "assets") {
              await app.run(`document.querySelector('.thh .te-ab').click()`);
              missing = await app.until(`!!document.querySelector('.th > .lnp.te-assets .te-rb')`, 5_000).then(() => null, () => "the drawer never opened");
              // Under a mouse, one row hovered: its fill and its Jump to turn, which come with the pointer.
              if (!missing && !device.touch) {
                const at = await app.run(`(() => { const b = document.querySelectorAll('.th > .lnp.te-assets .te-rb')[1]?.getBoundingClientRect(); return b ? { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) } : null; })()`);
                if (at) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
              }
            }
            // The focus as the keys give it: on a row, a kind, Close, the drawer's field or a part of the capsule.
            // Let go first: a press that opened the Outline has put it on the reader's row already, with no ring.
            if (!missing && FOCUS[scene]) {
              missing = await app.run(`(() => { const e = ${FOCUS[scene]}; e?.blur(); e?.focus({ preventScroll: true, focusVisible: true }); return e?.matches(':focus-visible') ? null : 'no focus to see'; })()`);
            }
            await sleep(700);
          } catch (e) {
            missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
          }
          const f = await app.run(FACTS).then((x) => ({ ...x, bare: scene.includes("short") || scene.endsWith("many") || /of-(14|40)$/.test(scene) })).catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) }));
          const ink = f.rail ? await paintedMark(app).catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) })) : null;
          const file = `${device.name}-${mode}-${scene}.${format}`;
          const g = await app.send("Page.captureScreenshot", format === "png" ? { format: "png" } : { format: "webp", quality: 80 });
          writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
          // The capsule close to (SHOT_CLOSE=1): its mark, its steps and its fill, four times the size. 7px round it:
          // the Outline begins 8px to one side of it, and this browser's scroll bar (a Mac draws none at rest) 8px to the other.
          if (process.env.SHOT_CLOSE && f.rail) {
            const c = await app.send("Page.captureScreenshot", { format: "png", clip: { x: f.rail.left - 7, y: f.rail.top - 7, width: f.rail.w + 14, height: f.rail.h + 14, scale: 4 } });
            writeFileSync(join(out, file.replace(/\.\w+$/, "-close.png")), Buffer.from(c.data, "base64"));
          }
          // And the Outline (or the drawer) with the capsule by it, in High Contrast: twice the size.
          const panel = f.outline ?? f.assets;
          if (process.env.SHOT_CLOSE && FORCED[scene] && panel) {
            const [l, t, e, b] = [Math.min(panel.left, f.rail?.left ?? f.vw), panel.top, Math.max(panel.right, f.rail?.right ?? 0), panel.bottom];
            const x = Math.max(0, l - 12), y = Math.max(0, t - 12);
            const c = await app.send("Page.captureScreenshot", { format: "png", clip: { x, y, width: Math.min(f.vw, e + 12) - x, height: Math.min(f.vh, b + 12) - y, scale: 2 } });
            writeFileSync(join(out, file.replace(/\.\w+$/, "-panel.png")), Buffer.from(c.data, "base64"));
          }
          await after?.();
          if (scene.endsWith("forced")) await app.send("Emulation.setEmulatedMedia", { features: [] });
          // The mark's ring stands wider than the fill it is checked as (thread-ergonomics-e2e.test.mjs reads it whole).
          if (FOCUS[scene]?.includes(".te-trg") && f.fills) f.fills = [];
          const failed = f.error
            ? [`no facts: ${f.error}`]
            : [...(missing ? [missing] : []), ...(scene === "tile" ? checkTile(f) : scene === "rtl" ? checkRtl(f) : checkShot(f, scene.startsWith("folded") ? { ...device, rail: true } : device, ["folded", "folded-scrub", "folded-scrub-many", "peek", "short-peek", "many", "step", "earlier", "scrub"].includes(does) ? "outline" : does === "assets" || does === "outline" ? does : "head")), ...(ink ? (ink.error ? [`the mark's pixels: ${ink.error}`] : checkPainted(ink, f.place, scene.endsWith("forced") ? 7 : 3)) : []), ...(scene === "folded-rest" ? checkRest(f) : []), ...checkEnds(f, device, does), ...checkGrid(f)];
          if (scene === "tile") await cuaHold({});
          for (const m of failed) {
            fails.push(`${file}: ${m}`);
            console.log(`FAIL ${file}: ${m}`);
          }
          manifest.push({ file, device: device.name, mode, scene, missing, facts: f, ink, fails: failed });
          console.log(`${file}: ${failed.length ? "FAIL" : "ok"} ${J({ place: f.place, ink, rail: f.rail, drawn: f.drawn, outline: f.outline && { mode: f.outline.mode, rows: f.outline.rows?.length }, assets: f.assets && { mode: f.assets.mode, rows: f.assets.rows?.length }, button: f.button })}`);
          // Wave N13 follow-up Fix 1: on a computer, a chosen filter pill keyboard-focused (its 9% fill kept), drawn too.
          if (scene === "outline" && !missing && device.name.startsWith("desktop")) {
            const pill = await app.run(`(() => { const p = [...document.querySelectorAll('.th > .te-ol .te-pill')][1]; if (!p) return false; p.click(); p.focus({ preventScroll: true }); return true; })()`).catch(() => false);
            if (pill) {
              const sel = '.th > .te-ol .te-pill[aria-pressed="true"]';
              await app.send("DOM.enable");
              await app.send("CSS.enable");
              const { root } = await app.send("DOM.getDocument", { depth: 0 });
              const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: sel });
              if (nodeId) await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["focus", "focus-visible"] });
              await sleep(400);
              const fill = await app.run(`getComputedStyle(document.querySelector(${J(sel)})).backgroundColor`).catch(() => null);
              const focusFile = `${device.name}-${mode}-outline-pillfocus.${format}`;
              const gf = await app.send("Page.captureScreenshot", format === "png" ? { format: "png" } : { format: "webp", quality: 80 });
              writeFileSync(join(out, focusFile), Buffer.from(gf.data, "base64"));
              if (nodeId) await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] }).catch(() => {});
              manifest.push({ file: focusFile, device: device.name, mode, scene: "outline-pillfocus", missing: null, facts: { fill }, fails: [] });
              console.log(`${focusFile}: ok ${J({ fill })}`);
            }
          }
        }
      }
    }
    const errors = app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
    writeFileSync(join(out, "manifest.json"), J({ seeded: w, shots: manifest, fails, errors: errors.slice(0, 20) }, null, 2));
    console.log(`shots ${manifest.length}, fails ${fails.length}, page errors ${errors.length}`);
  } finally {
    await app.close();
  }
  process.exit(fails.length ? 1 : 0);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) await main();
