// A document's strip and the Edit | Pages switch at its end, measured in a page: shared by
// `docs-view-switch-pin-browser.test.mjs` (which holds the numbers), `docs-view-switch-pin-shots.mjs` (which writes them
// next to its pictures) and `docs-view-switch-pin.test.mjs` (which reads the stylesheets by the numbers here).

import { MAIN } from "./minimal-chrome-probe.mjs";

const J = JSON.stringify;
export { MAIN };

/** The strip in the document's head band (what scrolls), the block its tools stand in, and the switch, that block's child. */
export const ROW = `${MAIN} .dlv-docs-head .dlv-office-tools[data-strip]`;
export const RUN = `${ROW} > .dlv-strip-run`;
export const SWITCH = `${RUN} > .dlv-office-viewswitch`;
/** The ground behind the pinned switch (office/css/document.css): how far it reaches before the switch while the strip
 * has more past it (its fade) and when it has not (a pixel), and the room after the switch to the strip's edge. */
export const FADE = 32;
export const EDGE = 1;
export const ROOM = 8;
/** The room between the host's eye and the switch after it: the switch's own (8px, document.css) and the strip's gap (2px). */
export const AFTER_EYE = 10;
/** The desktop sizes the switch was cut or off the edge at, with a document that has headings. */
export const SIZES = [[1440, 900], [1366, 768], [1280, 800]];
/** A document beside its thread, by the Side Panel's width: the switch is pinned from 600px (`BESIDE`), and under that
 * (`SLIM`) the strip is a phone's, one row with nothing pinned. */
export const BESIDE = 680;
export const SLIM = 560;

/** What a tool is called: its label, or its word. */
export const LABEL = `(x) => x.getAttribute("aria-label") || x.textContent.trim()`;

/** The strip as it is drawn, read along the way it is written (the same numbers left to right and right to left:
 * `scrollLeft` is how far it is from its start, `fromEnd` the room after the switch, `fromStart` the room before the first tool): how far it scrolls, its own
 * far-end fade (`fade`: deliverables.css `--_fade-r`), the switch in it (`last`: it is the last of the strip's tools;
 * `cover`: from the switch's start to the strip's end, the strip's whole height, where no tool may show), the ground
 * behind it (`ground`: how far it reaches before the switch, that it is drawn as a fade and which way (`to`); null where the switch is
 * not pinned), the host's eye where the file has one (`eye`: its box, that the switch comes after it, its room before
 * the switch, that it is whole in the strip and clear of the switch, that a press on it reaches it, and `open`: its
 * list is shown, which ui-sdk draws in the strip, between the eye and the switch), the tools under the switch, and
 * the tool the keys are on. */
export const STRIP = `(() => {
  const row = document.querySelector(${J(ROW)});
  // (A build from before the block, which the shots script can be pointed at, has its tools in the strip itself.)
  const run = row?.querySelector(":scope > .dlv-strip-run") ?? row;
  const sw = run?.querySelector(":scope > .dlv-office-viewswitch");
  if (!row || !sw || !row.getClientRects().length) return null;
  const R = (e) => e.getBoundingClientRect();
  const px = (n) => Math.round(n * 100) / 100;
  const label = ${LABEL};
  const rtl = getComputedStyle(row).direction === "rtl";
  const b = R(row), s = R(sw);
  const pages = [...sw.querySelectorAll("button")].find((x) => x.textContent.trim() === "Pages");
  const p = R(pages);
  const tools = [...row.querySelectorAll("button")].filter((x) => !sw.contains(x) && x.getClientRects().length);
  const under = tools.filter((x) => R(x).right > s.left + 0.5 && R(x).left < s.right - 0.5);
  const after = getComputedStyle(sw, "::after");
  const eye = run.querySelector(":scope > .dlv-cap-pill");
  const e = eye ? R(eye) : null;
  const on = document.activeElement && row.contains(document.activeElement) && !sw.contains(document.activeElement) ? document.activeElement : null;
  return {
    window: innerWidth, rtl, scrollWidth: row.scrollWidth, clientWidth: row.clientWidth, scrollLeft: Math.round(Math.abs(row.scrollLeft)),
    more: row.hasAttribute("data-more"), fade: getComputedStyle(row).getPropertyValue("--_fade-r").trim(), outline: !!row.querySelector(".dlv-office-outline-toggle"),
    position: getComputedStyle(sw).position, coarse: matchMedia("(pointer: coarse)").matches, last: run.lastElementChild === sw && (run === row || row.lastElementChild === run),
    box: { x: px(s.left), y: px(s.top), w: px(s.width), h: px(s.height) },
    cover: { x: px(rtl ? b.left : s.left), y: px(b.top), w: px(rtl ? s.right - b.left : b.right - s.left), h: px(b.height) },
    fromEnd: px(rtl ? s.left - b.left : b.right - s.right), fromStart: px(((first) => (rtl ? b.right - first.right : first.left - b.left))(R([...run.children].find((x) => x.getClientRects().length)))), whole: s.left >= b.left - 0.5 && s.right <= b.right + 0.5,
    pagesWhole: p.width > 0 && p.left >= b.left - 0.5 && p.right <= b.right + 0.5 && pages.scrollWidth <= pages.clientWidth + 1,
    pagesHit: document.elementFromPoint(p.left + p.width / 2, p.top + p.height / 2) === pages,
    under: under.map(label), underOn: under.filter((x) => !x.disabled).map(label),
    ground: /^(none|normal)$/.test(after.content) ? null : { reach: px(parseFloat(after.width) - s.width - ${ROOM}), fades: after.backgroundImage.startsWith("linear-gradient("), to: after.backgroundImage.startsWith("linear-gradient(to left,") ? "left" : "right" },
    eye: e ? { label: label(eye), box: { x: px(e.left), y: px(e.top), w: px(e.width), h: px(e.height) }, before: !!(eye.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING), open: !!run.querySelector(":scope > .dlv-cap-pop"), gap: px(rtl ? e.left - s.right : s.left - e.right), whole: e.width > 0 && e.left >= b.left - 0.5 && e.right <= b.right + 0.5, clear: rtl ? e.left >= s.right - 0.5 : e.right <= s.left + 0.5, hit: eye.contains(document.elementFromPoint(e.left + e.width / 2, e.top + e.height / 2)) } : null,
    focused: on ? { label: label(on), clear: px(rtl ? R(on).left - s.right : s.left - R(on).right) } : null,
  };
})()`;

/**
 * The strip's length as it is, and in the same instant with the pin taken off (the switch back in the row's flow, no
 * ground behind it): what the pin adds to how far the strip scrolls. Read in one go, so nothing else that changes the
 * strip's length (a file's font name settling in it a moment after it opens) comes between the two.
 */
export const LENGTHS = `(() => {
  const row = document.querySelector(${J(ROW)});
  const pinned = row.scrollWidth;
  const off = document.createElement("style");
  off.textContent = ${J(`${SWITCH}{position:relative !important}${SWITCH}::after{content:none !important}`)};
  document.head.append(off);
  const plain = row.scrollWidth;
  off.remove();
  return { pinned, plain, again: row.scrollWidth };
})()`;

/**
 * Where the strip and everything in it is drawn, as it is and in the same instant with the tools' block boxless
 * (`display: contents`: each tool the strip's own child, as it was before the block): the two are the same to the
 * pixel, so the block lays the tools out as the strip does. Left to right the pin is the same either way, too.
 */
export const LAYOUT = `(() => {
  const row = document.querySelector(${J(ROW)});
  const read = () => { row.offsetWidth; return JSON.stringify([row.scrollWidth, row.scrollLeft, ...[row, ...row.querySelectorAll(":scope > .dlv-strip-run *")].map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 100) / 100); })]); };
  const block = read();
  const off = document.createElement("style");
  off.textContent = ${J(`${RUN}{display:contents !important}`)};
  document.head.append(off);
  const bare = read();
  off.remove();
  return { block, bare, again: read(), tools: row.querySelectorAll("button").length };
})()`;

/** Puts the keys on a tool of the strip by what it is called, as Tab would: the page scrolls it into view itself. */
export const focusTool = (name) => `(() => {
  const row = document.querySelector(${J(ROW)});
  const sw = document.querySelector(${J(SWITCH)});
  const label = ${LABEL};
  const tool = [...row.querySelectorAll("button")].find((x) => !sw.contains(x) && !x.disabled && x.getClientRects().length && label(x) === ${J(name)});
  tool?.focus();
  return !!tool;
})()`;

/**
 * A phone's strip, at the surface's foot: its two ends scrolled to, and the room there before the first of its tools and
 * after the last, along the way it is written.
 */
export const FOOT_ENDS = `(async () => {
  const row = document.querySelector(${J(`${MAIN} .dlv-bottom [data-strip]`)});
  const run = row?.querySelector(":scope > .dlv-strip-run") ?? row;
  const kids = run ? [...run.children].filter((x) => x.getClientRects().length) : [];
  if (!kids.length) return null;
  const rtl = getComputedStyle(row).direction === "rtl", px = (n) => Math.round(n * 100) / 100, R = (e) => e.getBoundingClientRect();
  const to = async (x) => { row.scrollLeft = rtl ? -x : x; await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); return R(row); };
  const a = await to(0), start = px(rtl ? a.right - R(kids[0]).right : R(kids[0]).left - a.left);
  const b = await to(99999), end = px(rtl ? R(kids.at(-1)).left - b.left : b.right - R(kids.at(-1)).right);
  await to(0);
  return { rtl, start, end };
})()`;

/** A press on the host's eye: it shows its list, or puts it away. */
export const pressEye = `(document.querySelector(${J(`${RUN} > .dlv-cap-pill`)}).click(), true)`;

/** Scrolls the strip `x` from its start, in the direction it is written (past its end: to its far end). */
export const scrollStrip = (x) => `((row) => (row.scrollLeft = (getComputedStyle(row).direction === "rtl" ? -1 : 1) * ${Number(x)}, true))(document.querySelector(${J(ROW)}))`;

/** Where a press puts the caret in the letter's words (a body paragraph in sight): with it there the tools say what the words are, so some are pressed. */
export const WORDS = `(() => {
  const p = [...document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})].find((x) => x.textContent.trim().length > 80 && x.getBoundingClientRect().top > 0);
  if (!p) return null;
  p.scrollIntoView({ block: "center", behavior: "instant" });
  const r = document.createRange(); r.selectNodeContents(p);
  const b = r.getClientRects()[0];
  return [b.left + 40, b.top + b.height / 2];
})()`;

/**
 * Each pressed tool that passes under the pinned switch, and how far from its start the strip is scrolled when the middle of
 * that tool is on the switch's end: half of it under the switch, half in the room after it.
 */
export const PRESSED = `(() => {
  const row = document.querySelector(${J(ROW)}), sw = document.querySelector(${J(SWITCH)});
  if (!row || !sw) return [];
  const rtl = getComputedStyle(row).direction === "rtl", label = ${LABEL}, s = sw.getBoundingClientRect(), most = row.scrollWidth - row.clientWidth;
  return [...row.querySelectorAll('[aria-pressed="true"]')].filter((x) => !sw.contains(x) && !x.disabled && x.getClientRects().length).map((x) => {
    const b = x.getBoundingClientRect(), mid = (b.left + b.right) / 2;
    return { label: label(x), at: Math.round(Math.abs(row.scrollLeft) + (rtl ? s.left - mid : mid - s.right)) };
  }).filter((x) => x.at > 0 && x.at < most);
})()`;
