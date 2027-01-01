// A control's face shows on what it stands on (rul_01MACWFTBZBF11Q0BDW97AMY11). With no line round anything, a fill that
// is the colour behind it is no face at all: a field with no edge, a chosen half of a track nobody can tell. A stylesheet
// cannot say so (which panel a rule lands on is the page's), so it is measured here, in Chrome on the demo hub:
//
//   - a field is told from what is behind it, by its own fill or by the well it is bare in;
//   - a control painted at rest is told from what is behind it;
//   - a control that is pressed, chosen or open is, too, and is told from the ones beside it that are not;
//   - the chosen half of a track stands as far inside it over, under and beside, and a picker in a row of tools is no
//     taller than they are; and a name typed never makes the signature's sheet scroll sideways;
//   - a row of tools holds all of its own: no tool and no caption hangs below it, over the file, and a caption wrapped
//     under its track starts on the track's edge; New slide stands 8px or more clear of the screen's edge;
//   - what is pointed at or pressed in Sheets' filter shows on the popover, clear of its edge, and under a finger is a 32px
//     pill in a 44px target;
//   - a tool the keys are on, or a control of Sheets' filter, is told from itself at rest, with no ring; on Edit | Pages and
//     Preview | Source from the other half too, and the chosen half stays the brighter one, wherever the keys are; a primary
//     (Save, Slides' Present) or a chosen one (a pressed or open tool, the scope of Sheets' Find) never takes the tone the
//     keys give a plain tool, nor reads as the unchosen one beside it; and in a strip that scrolls a tool is brought in
//     whole, clear of the fade at the strip's ends, whichever way the keys go; the bar's own buttons, a film's notes and a
//     PDF editor's tools as well;
//   - so are what scrolls under them, by the pixels painted (code is painted in a shadow root, over its host): a file of
//     code, a long text, on the page and over it, a table, a PDF's stage, a recording's timeline;
//   - under a finger a Find's fields and words, and a film's notes, are 32px faces in 44px targets;
//   - Slides' Present, pointed at or held, shows it, and stays a primary: never the grey step under its light words;
//   - pointed at, by the keys or both, a primary (a proposal's Accept, the signature's Use signature) shows it, and its
//     words are still read on its fill;
//   - in Light a pressed tool's step is the one of what it stands on: the ground's at a phone's foot, as in its bar, the
//     panel's on a panel, and a lighter one behind a whole page chosen;
//   - a phone's word that needs the member (Save failed, Conflict) stands 8px clear of the proposals' pill, either way;
//   - a phone's name starts in one place, at rest and with an edit, and Undo and Redo point the way the page reads;
//   - what a failed save and a conflict offer are 32px pills in 44px targets, 8px apart on one row, and a workbook's conflict
//     on a phone on its side is one row; a table's line that scrolls away leaves its word in a phone's bar;
//   - on a phone the row of sheet tabs brings the sheet in view's in whole, and stays where a person scrolled it through an
//     edit and its save;
//   - and right to left, the tracks, the strips and both Finds are held to the same.
//
// Each file's surface is opened, and the places that go wrong most: a view's two halves (Preview | Source, Unified |
// Split), more of a long file, a film's note chosen, a PDF's Pages | Outline, its organizer, a form's list under a finger,
// the signature's dialog, Docs' link, Sheets' Find (its scope moved by the arrows) and filter. A mouse at 1440×900, a
// finger at 834×1194 and 390×844, a mouse at 390×844, in Dark and in Light. `PILL_SHOTS=<folder>` keeps a picture of
// each. Skipped where there is no built hub or no Chrome.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { pickRevision } from "./canvas-focus-probe.mjs";

const J = JSON.stringify;
const HERE = dirname(fileURLToPath(import.meta.url));
const skip = !(existsSync(resolve(HERE, "../../../target/release/pill-hub")) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const SHOTS = process.env.PILL_SHOTS ? resolve(process.env.PILL_SHOTS) : null;
const MAIN = "section.dlv:not([data-placement=inline])";

/** The bookmarked form and the tax form the PDF suites are measured on (pdf-iter3a-browser.test.mjs), by their own source. */
function forms() {
  const src = readFileSync(join(HERE, "pdf-iter3a-browser.test.mjs"), "utf8");
  const take = (n) => {
    const at = src.indexOf(`function ${n}(`);
    assert.ok(at >= 0, `function ${n} in pdf-iter3a-browser.test.mjs`);
    return src.slice(at, src.indexOf("\n}\n", at) + 2);
  };
  return new Function("Buffer", `${take("formPdf")}\n${take("w9Pdf")}\nreturn { form: formPdf(), w9: w9Pdf() };`)(Buffer);
}

/**
 * In the page: every control drawn in the surface, or floating over it, whose face does not show, with what it was read
 * as. A colour is laid over what is behind it down to the first opaque one; two are told apart by their widest channel.
 */
const FACES = `(() => {
  const rgba = (c) => { const n = (c.match(/[\\d.]+(?:e-?\\d+)?/g) ?? []).map(Number); return c.startsWith("color(") ? [n[0] * 255, n[1] * 255, n[2] * 255, n[3] ?? 1] : [n[0], n[1], n[2], n[3] ?? 1]; };
  const over = (top, under) => under.map((u, i) => (i === 3 ? 1 : top[i] * top[3] + u * (1 - top[3])));
  const own = (e, pseudo) => { const s = getComputedStyle(e, pseudo); if (pseudo && (s.content === "none" || s.position !== "absolute" || parseFloat(s.width) < e.clientWidth * 0.9)) return [0, 0, 0, 0]; return rgba(s.backgroundColor); };
  const behind = (e) => { const stack = []; for (let n = e; n; n = n.parentElement) { for (const c of n === e ? [] : [own(n, "::before"), own(n)]) { stack.push(c); if (c[3] === 1) return stack.reverse().reduce((u, t) => over(t, u), [0, 0, 0, 1]); } } return stack.reverse().reduce((u, t) => over(t, u), [255, 255, 255, 1]); };
  const apart = (a, b) => Math.max(...[0, 1, 2].map((i) => Math.abs(a[i] - b[i])));
  const drawn = (e) => e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) && e.getBoundingClientRect().width > 8 && e.getBoundingClientRect().height > 8;
  const say = (c) => c.slice(0, 3).map(Math.round).join(",");
  const name = (e) => (e.getAttribute("aria-label") ?? e.getAttribute("placeholder") ?? e.textContent.trim()).slice(0, 30) + " <" + e.tagName.toLowerCase() + "." + [...e.classList].slice(0, 3).join(".") + ">";
  // The paper (white in both modes), a colour's own swatch and the app's own parts beside the file are not the chrome's;
  // Docs' and Slides' Find turn their chevron and take no face open: the field it opened says the rest.
  const NOT = ".dlv-doc, .dlv-grid, .dlv-od-slide, .dlv-od-film, .dla-pdf-page, .dla-grid, .dla-md-body, .dlv-notes, .u-toasts, .pdfe-pad, [class*=swatch], [class*=pdfe-pop-ink], video-player, .dla-vjs, .dlv-docfind-more, .dlv-sp-find-more";
  // A row of tools is never a field's well, however slim it is.
  const BAND = ".dlv-bar, .dlv-tools, [data-strip], .dlv-office-tools, .dla-tools, .pdfe-bar, .pdfe-groups, .pdfe-sub, .dlv-formula, .dla-cellbar";
  const roots = [document.querySelector(${J(MAIN)}), ...[...document.querySelectorAll(".upop, .pdfe-scrim, .pdfe-fsheet")].filter((p) => !p.closest(${J(MAIN)}))].filter(Boolean);
  const all = [...new Set(roots.flatMap((r) => [...r.querySelectorAll("button, select, textarea, input:not([type=checkbox],[type=radio],[type=file],[type=color]), [role=tab], [role=radio]")]))].filter((e) => drawn(e) && !e.closest(NOT));
  const on = (e) => ["aria-pressed", "aria-selected", "aria-checked", "aria-expanded"].some((a) => e.getAttribute(a) === "true") || e.hasAttribute("data-selected");
  const bad = [], seen = { fields: 0, painted: 0, on: 0 };
  for (const e of all) {
    const mine = own(e), under = behind(e), face = over(mine, under), field = /^(INPUT|SELECT|TEXTAREA)$/.test(e.tagName);
    if (field) {
      seen.fields++;
      let d = apart(face, under), at = e;
      // Bare in a well: the well (a stepper's track, a phone's Find) is its face, if it is no more than the field's own size round it.
      for (let n = 0; d < 6 && n < 3 && at.parentElement && !at.parentElement.matches(BAND) && at.parentElement.getBoundingClientRect().height <= e.getBoundingClientRect().height + 14; n++) { at = at.parentElement; const c = own(at, "::before")[3] ? own(at, "::before") : own(at); if (c[3]) d = apart(over(c, behind(at)), behind(at)); }
      if (d < 6) bad.push("a field with no edge: " + name(e) + " " + say(face) + " on " + say(under));
    } else if (on(e)) {
      seen.on++;
      if (apart(face, under) < 8) bad.push("pressed, and it does not show: " + name(e) + " " + say(face) + " on " + say(under));
      const twin = [...(e.parentElement?.children ?? [])].find((x) => x !== e && x.tagName === e.tagName && x.className === e.className && drawn(x) && !on(x));
      if (twin && apart(face, over(own(twin), behind(twin))) < 8) bad.push("pressed as the one beside it is not: " + name(e) + " " + say(face));
    } else if (mine[3] > 0) {
      seen.painted++;
      if (apart(face, under) < 6) bad.push("a face the colour behind it: " + name(e) + " " + say(face) + " on " + say(under));
    }
  }
  return { bad: [...new Set(bad)], seen };
})()`;

/** In the page: every chosen half not seated evenly in its track, every picker in a row of tools taller than they are,
 *  every tool or caption that hangs below its row, a wrapped caption off its track's edge, and New slide at the screen's. */
const SEATED = `(() => {
  const px = (v) => parseFloat(v) || 0, bad = [];
  const face = (e) => { const b = e.getBoundingClientRect(), s = getComputedStyle(e), k = s.backgroundClip === "padding-box" ? ["Top", "Right", "Bottom", "Left"].map((d) => px(s["border" + d + "Width"])) : [0, 0, 0, 0]; return { top: b.top + k[0], right: b.right - k[1], bottom: b.bottom - k[2], left: b.left + k[3] }; };
  for (const t of document.querySelectorAll(".dla-seg, .dlv-office-viewswitch")) {
    const on = t.querySelector('[aria-pressed="true"]');
    if (!on || !t.getClientRects().length) continue;
    const b = t.getBoundingClientRect(), h = px(getComputedStyle(t, "::before").height), top = b.top + (b.height - h) / 2, f = face(on), rtl = getComputedStyle(t).direction === "rtl", first = on === t.querySelector("button");
    const room = [f.top - top, top + h - f.bottom, first !== rtl ? f.left - b.left : b.right - f.right];
    if (room.some((r) => Math.abs(r - 2) > 0.6)) bad.push("not seated in its track: " + on.textContent.trim() + ", " + room.map((r) => r.toFixed(1)).join(" over, ") + " beside");
  }
  for (const e of document.querySelectorAll(".dla-tools .dlv-pick > select")) {
    if (!e.getClientRects().length) continue;
    const tall = (x) => face(x).bottom - face(x).top, beside = Math.max(...[...e.closest(".dla-tools").querySelectorAll(".dla-tool")].map(tall));
    if (tall(e) > beside + 0.5) bad.push("a picker taller than the tools beside it: " + tall(e) + " over " + beside);
  }
  for (const row of document.querySelectorAll(".dla-tools")) {
    if (!row.getClientRects().length) continue;
    const foot = row.getBoundingClientRect().bottom;
    const track = row.querySelector(".dla-seg"), said = track?.nextElementSibling;
    if (said?.matches(".dla-readout") && said.getClientRects().length && said.getBoundingClientRect().top >= track.getBoundingClientRect().bottom - 1) {
      const a = said.getBoundingClientRect(), b = track.getBoundingClientRect(), s = getComputedStyle(said), off = s.direction === "rtl" ? b.right - (a.right - px(s.paddingRight)) : a.left + px(s.paddingLeft) - b.left;
      if (Math.abs(off) > 0.6) bad.push("a wrapped caption off its track's edge: " + said.textContent.trim().slice(0, 40) + ", " + off.toFixed(1));
    }
    for (const e of row.querySelectorAll(".dla-readout, .dla-tool")) if (e.getClientRects().length && e.getBoundingClientRect().bottom > foot + 0.5) bad.push("hangs below its row of tools: " + e.textContent.trim().slice(0, 40) + ", " + (e.getBoundingClientRect().bottom - foot).toFixed(1));
  }
  for (const e of document.querySelectorAll(".dlv-sp-new")) {
    const b = e.getBoundingClientRect(), clear = Math.min(b.left, innerWidth - b.right);
    if (e.getClientRects().length && clear < 7.5) bad.push("New slide " + clear.toFixed(1) + " from the screen's edge");
  }
  const sheet = document.querySelector(".pdfe-dialog");
  if (sheet && sheet.scrollWidth > sheet.clientWidth) bad.push("a name wider than the signature's sheet: " + sheet.scrollWidth + " in " + sheet.clientWidth);
  return bad;
})()`;

/**
 * In the page, the keys having been used last: each of `what` focused in turn, and every one whose place does not show: a
 * ring, a fill it had at rest, on a track a half that reads as the other or outshines the chosen one, or off one a primary
 * or a chosen control in the keys' tone of a plain tool, or reading as the unchosen one beside it. A box of the filter's
 * shows it on its row or, under a finger, on its words. `held`: the primaries and chosen ones walked, by name.
 * A step is 8 levels or more. A Find's words, a film's notes and a PDF rail's rows also stand 12 off what is behind them
 * (one between its rest and its ground sinks into it) and 8 off a chosen one at rest. A button in Notes is walked only
 * where `what` names it there.
 */
const KEYED = (what) => `(async () => {
  const bad = [], from = document.activeElement, plain = [], held = [];
  let seen = 0;
  const chosen = (e) => ["aria-pressed", "aria-expanded", "aria-checked", "aria-selected"].some((a) => e.getAttribute(a) === "true") || e.hasAttribute("data-selected") || (e.getAttribute("aria-current") ?? "false") !== "false";
  const CLEAR = ".dlv-docfind, .dlv-ss-find, .dlv-sp-find, .dlv-mfind, .dla-review-notes, .pdfe-outline, .pdfe-annots";
  // A colour over what is behind it, as the page paints it: a canvas reads any colour space the same way.
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const TRACK = ".dlv-office-viewswitch, .dla-seg";
  const shown = (e) => { const fills = []; for (let n = e.closest(".dlv-filter-item")?.querySelector("span") ?? e; n; n = n.parentElement) { fills.push(getComputedStyle(n).backgroundColor); if (n.matches(TRACK + ", .dlv-filter-btn, .pdfe-size, .dla-stepper")) fills.push(getComputedStyle(n, "::before").backgroundColor); } pen.clearRect(0, 0, 1, 1); for (const f of fills.reverse()) { pen.fillStyle = f; pen.fillRect(0, 0, 1, 1); } return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const apart = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
  // Where a fill comes to rest: a PDF's tools take theirs in a short transition.
  const rested = () => { for (const a of document.getAnimations()) if (a instanceof CSSTransition) a.finish(); };
  const light = (c) => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  const all = [...document.querySelectorAll(${J(what)})].filter((e) => !e.disabled && e.getClientRects().length && (${what.includes(".dlv-notes ")} || !e.closest(".dlv-notes")));
  for (const e of all) {
    // At rest, the keys are on another (never on nothing: a popover left without the focus may close).
    if (e === document.activeElement) all.find((x) => x !== e)?.focus({ preventScroll: true });
    rested();
    const name = (e.getAttribute("aria-label") ?? (e.closest(".dlv-filter-item") ?? e).textContent.trim()).slice(0, 30), rest = shown(e);
    e.focus({ preventScroll: true, focusVisible: true });
    if (!e.matches(":focus-visible")) continue;
    rested();
    seen++;
    const now = shown(e), other = e.closest(TRACK) && [...e.parentElement.children].find((x) => x !== e && x.matches("button"));
    if (getComputedStyle(e).outlineStyle !== "none") bad.push("a ring on the keys' tool: " + name);
    const behind = shown(e.parentElement), clear = e.closest(CLEAR);
    if (apart(rest, now) < 8) bad.push("the keys' place does not show: " + name + ", " + rest + " then " + now);
    if (clear) {
      if (apart(now, behind) < 12) bad.push("the keys' one sinks into what is behind it: " + name + ", " + now + " on " + behind);
      for (const x of clear.querySelectorAll("button")) if (x !== e && x.getClientRects().length && chosen(x) && apart(shown(x), shown(x.parentElement)) >= 6 && apart(now, shown(x)) < 8) bad.push("the keys' one reads as the chosen one: " + name + ", " + now + " by " + shown(x));
    }
    if (other && apart(now, shown(other)) < 8) bad.push("the keys' half reads as the other: " + name + ", " + now + " by " + shown(other));
    const [half, not] = other && e.getAttribute("aria-pressed") === "true" ? [now, shown(other)] : [other && shown(other), now];
    if (other && light(half) - light(not) < 8) bad.push("the chosen half is not the brighter: the keys on " + name + ", " + half + " by " + not);
    // (A colour's chosen one is told by the ring round it: its plate is every swatch's.)
    if (other || e.matches("[class*=swatch], .pdfe-pop-ink")) continue;
    // Off a track: a primary (Present is one by its own class) or a chosen one goes on from its own fill.
    if (!e.matches(".is-primary, .dlv-sp-present-btn") && !chosen(e)) { plain.push(now); continue; }
    held.push({ name, now });
    const beside = [...e.parentElement.children].find((x) => x !== e && x.className === e.className && x.getClientRects().length && !chosen(x));
    if (beside && apart(now, shown(beside)) < 8) bad.push("the keys' chosen one reads as the one beside it: " + name + ", " + now + " by " + shown(beside));
  }
  for (const h of held) {
    const as = plain.find((p) => apart(h.now, p) < 8);
    if (as) bad.push("a primary or chosen one in a plain tool's tone under the keys: " + h.name + ", " + h.now + " by " + as);
  }
  // Along each strip and back, scrolled as the browser scrolls for the keys (WebKit does it a moment after the focus).
  for (const strip of new Set(all.map((e) => e.closest("[data-strip]")).filter(Boolean))) {
    const own = all.filter((e) => strip.contains(e) && e.offsetWidth <= 64), was = strip.scrollLeft;
    strip.scrollLeft = 0;
    for (const e of [...own, ...own.toReversed()]) {
      e.focus({ focusVisible: true });
      if (e !== document.activeElement) continue;
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 20)));
      const b = e.getBoundingClientRect(), s = strip.getBoundingClientRect(), at = Math.abs(strip.scrollLeft), run = strip.scrollWidth - strip.clientWidth, rtl = getComputedStyle(strip).direction === "rtl";
      const near = rtl ? s.right - b.right : b.left - s.left, far = rtl ? b.left - s.left : s.right - b.right;
      if ((at > 1 && near < 23.5) || (run - at > 1 && far < 31.5)) bad.push("the keys' tool under the strip's fade: " + (e.getAttribute("aria-label") ?? e.textContent.trim()).slice(0, 30) + ", " + Math.round(near) + " from its start and " + Math.round(far) + " from its end");
    }
    strip.scrollLeft = was;
  }
  document.activeElement?.blur?.();
  from?.focus?.({ preventScroll: true });
  return { bad: [...new Set(bad)], seen, held: held.map((h) => h.name) };
})()`;
/** In the page: a quiet control of Sheets' filter as it is painted now, and where its face stands in the popover. */
const QUIET = (n) => `(() => {
  const pop = [...document.querySelectorAll(".dlv-filter-pop")].find((x) => x.getClientRects().length), e = [...pop.querySelectorAll(".dlv-filter-bulk>.dlv-link, .dlv-filter-item, .dlv-filter-actions .dlv-btn:not(.is-primary)")].filter((x) => x.getClientRects().length && !x.disabled)[${n}];
  if (!e) return null;
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const fills = []; for (let x = e; x; x = x.parentElement) fills.push(getComputedStyle(x).backgroundColor);
  for (const f of fills.reverse()) { pen.fillStyle = f; pen.fillRect(0, 0, 1, 1); }
  const b = e.getBoundingClientRect(), s = getComputedStyle(e), clear = s.backgroundClip === "padding-box" ? parseFloat(s.borderTopWidth) : 0;
  return { name: e.textContent.trim(), bulk: e.matches(".dlv-link"), row: e.matches(".dlv-filter-item"), x: b.left + b.width / 2, y: b.top + b.height / 2, fill: [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3), tall: b.height, face: b.height - 2 * clear, off: b.left + clear - pop.getBoundingClientRect().left, on: e.matches(":hover"), down: e.matches(":active") };
})()`;
/** In the page: the fill of the one drawn control `sel` names, as painted over what is behind it, and where it is. */
const FILL = (sel) => `(() => {
  const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length);
  if (!e) return null;
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const fills = []; for (let x = e; x; x = x.parentElement) fills.push(getComputedStyle(x).backgroundColor);
  for (const f of fills.reverse()) { pen.fillStyle = f; pen.fillRect(0, 0, 1, 1); }
  const b = e.getBoundingClientRect(), fill = [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3);
  pen.fillStyle = getComputedStyle(e).color; pen.fillRect(0, 0, 1, 1);
  return { fill, ink: [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3), x: b.left + b.width / 2, y: b.top + b.height / 2, on: e.matches(":hover"), down: e.matches(":active"), keys: e.matches(":focus-visible") };
})()`;
/** In the page: the text's colour at `part` per cent over the ground, as painted. */
const STEP = (part) => `(() => {
  const e = document.querySelector(${J(MAIN)}).appendChild(Object.assign(document.createElement("i"), { style: "position:absolute;background-color:color-mix(in srgb,var(--u-text) ${part}%,var(--u-ground))" }));
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  pen.fillStyle = getComputedStyle(e).backgroundColor; pen.fillRect(0, 0, 1, 1); e.remove();
  return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3);
})()`;
/** In the page, a phone's bar with a proposal waiting, its state word made each one that needs the member: how far the word
 *  stands from `Rev N ▾` before it on the name's second line, in the way the page reads, and whether it is drawn whole. */
const WORDS = `(() => {
  const save = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-save`)}), rev = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev-btn`)}), was = save.className, held = [...save.childNodes].map((n) => n.data);
  const out = [["is-error", "Save failed"], ["is-conflict", "Conflict"]].map(([cls, word]) => {
    save.className = "dlv-save " + cls;
    const text = save.appendChild(document.createTextNode(word)), s = save.getBoundingClientRect(), p = rev.getBoundingClientRect(), rtl = getComputedStyle(save).direction === "rtl", bar = save.closest(".dlv-bar").getBoundingClientRect();
    const whole = save.scrollWidth <= save.clientWidth + 1;
    text.remove();
    return { word, rtl, gap: Math.round((rtl ? p.left - s.right : s.left - p.right) * 10) / 10, drawn: whole && s.width > 20 && s.left >= bar.left && s.right <= bar.right };
  });
  save.className = was;
  return { out, same: held.join("|") === [...save.childNodes].map((n) => n.data).join("|") };
})()`;
/** How far a word is told from its fill, as WCAG measures it. */
const contrast = (a, b) => {
  const [x, y] = [a, b].map((c) => c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0)).sort((m, n) => n - m);
  return (x + 0.05) / (y + 0.05);
};
/** The primary pointed at, by view. */
const POINTED = { "xlsx-proposal": `${MAIN} .dlv-proposal-actions .dlv-btn.is-primary`, "pdf-signature": ".pdfe-dialog-foot .dlv-btn.is-primary" };
/** In Light, whose step a pressed tool or a chosen page is, by view and device: what it is, and the text's share of it. */
const STEPS = {
  "pdf-edit phone": [["the bar's Edit", `${MAIN} .dlv-bar .pdfe-toggle[aria-pressed="true"]`, 12], ["the foot's tool", `${MAIN} .dlv-bottom .pdfe-tool[aria-pressed="true"]`, 12]],
  "pdf-edit desktop": [["the bar's tool", `${MAIN} .pdfe-bar .pdfe-tool[aria-pressed="true"]`, 22]],
  "pdf-page-chosen tablet": [["the chosen page", `${MAIN} .pdfe-thumb[data-chosen]`, 18]], "pdf-page-chosen phone": [["the chosen page", `${MAIN} .pdfe-thumb[data-chosen]`, 18]],
};
/** In the page: a Find's fields and words, a film's notes, or a PDF page's own tools, under a finger that are not a 32px
 *  face in a 44px target; and a page's tools that are cut by the rail or the sheet they stand in. */
const PLATES = `(() => {
  const bad = [];
  let seen = 0;
  for (const e of document.querySelectorAll(":is(.dlv-docfind, .dlv-ss-find, .dlv-sp-find):not(.dlv-mfind) :is(.dlv-input, .dlv-tool, .dlv-btn), .dla-review-chip, .pdfe-thumb-tools .pdfe-mini")) {
    if (!e.getClientRects().length) continue;
    seen++;
    const s = getComputedStyle(e), tall = e.getBoundingClientRect().height, face = s.backgroundClip === "padding-box" ? tall - parseFloat(s.borderTopWidth) - parseFloat(s.borderBottomWidth) : tall;
    if (tall < 43.5 || Math.abs(face - 32) > 0.5) bad.push("a " + face + "px face in a " + tall + "px target: " + (e.getAttribute("aria-label") ?? e.textContent.trim()).slice(0, 30));
    if (!e.matches(".pdfe-mini")) continue;
    // As wide as it is tall; its page's column holds it, and the list of pages does not cut it (a phone's runs sideways).
    const b = e.getBoundingClientRect(), page = e.closest(".pdfe-thumb").getBoundingClientRect(), list = e.closest(".pdfe-thumbs"), l = list.getBoundingClientRect(), side = innerWidth <= 480;
    if (Math.abs(b.width - 44) > 0.5) bad.push("a page's tool " + b.width + "px wide: " + e.getAttribute("aria-label"));
    if (b.left < page.left - 0.5 || b.right > page.right + 0.5) bad.push("a page's tool outside its page's column: " + e.getAttribute("aria-label"));
    if (!side && (b.left < l.left - 0.5 || b.right > l.right + 0.5)) bad.push("a page's tool cut by the rail: " + e.getAttribute("aria-label"));
    if (side && b.bottom > Math.min(l.bottom, innerHeight) + 0.5) bad.push("a page's tool cut by the sheet: " + e.getAttribute("aria-label"));
  }
  return { bad: [...new Set(bad)], seen };
})()`;
/** In the page: the bar's name, cut or whole: how many of its first letters are drawn clear of the ellipsis, in the way it
 *  is written, and every two targets of the bar that lie over each other. */
const NAMED = `(() => {
  const h = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-title`)}), stem = h.querySelector(".dlv-title-stem"), t = stem.firstChild, box = h.getBoundingClientRect(), own = getComputedStyle(stem).display === "inline" ? box : stem.getBoundingClientRect(), cut = [h, stem].some((e) => e.scrollWidth > e.clientWidth + 1), rtl = getComputedStyle(h).direction === "rtl";
  const pen = document.createElement("canvas").getContext("2d");
  pen.font = getComputedStyle(h).font;
  const dots = cut ? pen.measureText("\u2026").width : 0;
  let letters = 0;
  for (let i = 0; i < t.length; i++) { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); const b = r.getBoundingClientRect(); if (rtl ? b.left >= own.left + dots - 0.5 : b.right <= own.right - dots + 0.5) letters++; else break; }
  const at = [...document.querySelectorAll(${J(`${MAIN} .dlv-bar :is(button, .dlv-title)`)})].filter((e) => e.getClientRects().length).map((e) => ({ e, b: e.getBoundingClientRect() })), over = [];
  for (const [i, x] of at.entries()) for (const y of at.slice(i + 1)) if (x.b.left < y.b.right - 0.5 && y.b.left < x.b.right - 0.5 && x.b.top < y.b.bottom - 0.5 && y.b.top < x.b.bottom - 0.5) over.push((x.e.getAttribute("aria-label") ?? x.e.textContent) + " over " + (y.e.getAttribute("aria-label") ?? y.e.textContent));
  return { letters, of: t.length, width: Math.round(box.width), over };
})()`;
/** In the page, a phone's bar as it is drawn: each part of it (the name, the revision, the pill, a word, every button), which
 *  of them lie over each other, how close two faces come, and what its state word, its pill and its revision say. */
const BARE = `(() => {
  const s = document.querySelector(${J(MAIN)}), bar = s.querySelector(":scope > .dlv-bar"), R = (v) => Math.round(v * 10) / 10;
  const drawn = (e) => !!e && e.getClientRects().length > 0 && e.getBoundingClientRect().width > 2, name = (e) => e.getAttribute("aria-label") ?? e.className.split(" ").find((c) => c !== "dlv-btn") ?? e.className;
  const parts = [...bar.querySelectorAll(".dlv-bar-slot[data-slot=left] > *, .dlv-bar-slot:not([data-slot=left]) button")].filter(drawn).map((e) => { const b = e.getBoundingClientRect(), c = getComputedStyle(e), k = c.backgroundClip === "padding-box" ? parseFloat(c.borderLeftWidth) : 0; return { is: name(e), words: e.matches(".dlv-lead, .dlv-at") || (bar.dataset.steps === "2" && innerWidth < 600 && e.matches(".dlv-rev, .dlv-save")), press: e.matches("button:not(.dlv-rev-btn)"), l: b.left, r: b.right, t: b.top, b: b.bottom, fl: b.left + k, fr: b.right - k }; }).sort((x, y) => x.l - y.l);
  const face = (e) => { const x = e.getBoundingClientRect(), c = getComputedStyle(e), k = (v) => (c.backgroundClip === "padding-box" ? parseFloat(v) || 0 : 0); return { l: x.left + k(c.borderLeftWidth), r: x.right - k(c.borderRightWidth), t: x.top + k(c.borderTopWidth), b: x.bottom - k(c.borderBottomWidth), tall: x.height, wide: x.width }; };
  const over = [], b = bar.getBoundingClientRect(), save = bar.querySelector(".dlv-save"), pill = bar.querySelector(".dlv-proposal-pill"), marked = s.querySelector(".dlv-save-notice"), rev = bar.querySelector(".dlv-rev");
  parts.forEach((x, i) => parts.slice(i + 1).forEach((y) => { if (x.l < y.r - 0.5 && y.l < x.r - 0.5 && x.t < y.b - 0.5 && y.t < x.b - 0.5) over.push(x.is + " over " + y.is + " by " + R(Math.min(x.r, y.r) - Math.max(x.l, y.l))); }));
  return {
    rtl: getComputedStyle(bar).direction === "rtl", parts: parts.map((x) => [x.is, R(x.l), R(x.r)]), over, out: parts.filter((x) => x.l < b.left - 0.5 || x.r > b.right + 0.5).map((x) => x.is),
    small: parts.filter((x) => x.press && Math.min(x.r - x.l, x.b - x.t) < 43.9).map((x) => x.is), faces: R(Math.min(...parts.slice(1).map((x, i) => (x.words || parts[i].words || x.t >= parts[i].b - 0.5 || parts[i].t >= x.b - 0.5 ? Infinity : x.fl - parts[i].fr)))),
    trail: ((c, t) => (c ? R(Math.max(t.left - c.right, c.left - t.right)) : null))(bar.querySelector(".dlv-lead")?.getBoundingClientRect(), bar.querySelector(".dlv-title").getBoundingClientRect()),
    up: R(Math.min(...[...bar.querySelectorAll(".dlv-lead button")].map((e) => { const r = e.getBoundingClientRect(); return Math.min(r.width, r.height); }))),
    name: R(bar.querySelector(".dlv-title").getBoundingClientRect().width), save: { said: save.textContent.trim(), drawn: drawn(save), live: save.getAttribute("role") + " " + save.getAttribute("aria-live") }, pill: drawn(pill), listed: !!pill?.hasAttribute("data-listed"),
    rev: rev?.getAttribute("aria-label") ?? rev?.textContent.trim() ?? null, history: [...bar.querySelectorAll(".dlv-nav-tools .dlv-tool-group button")].filter(drawn).length, edit: drawn(bar.querySelector(".dlv-nav-tools .pdfe-toggle")),
    end: R(getComputedStyle(bar).direction === "rtl" ? parts[0].l - b.left : b.right - parts.at(-1).r),
    start: ((t) => R(getComputedStyle(bar).direction === "rtl" ? b.right - t.right : t.left - b.left))(bar.querySelector(".dlv-title").getBoundingClientRect()),
    // Its pills by their faces: how far apart, how tall (and each one's target), and how far the row stands in from the line's edges.
    line: marked && ((acts) => {
      const n = marked.getBoundingClientRect(), at = acts.map(face).sort((x, y) => x.l - y.l);
      return { shown: drawn(marked), acts: acts.map((e) => e.textContent.trim()), pills: acts.every((e) => e.matches(".dlv-retry")), row: at.every((x) => Math.abs(x.t - at[0].t) < 1), apart: at.length > 1 ? R(at[1].l - at[0].r) : null, faces: at.map((x) => R(x.b - x.t)), targets: at.every((x) => x.tall >= 43.9 && x.wide >= 43.9), inside: at.every((x) => x.l >= n.left && x.r <= n.right && x.t >= n.top && x.b <= n.bottom), under: R(n.bottom - Math.max(...at.map((x) => x.b))), tall: R(n.height) };
    })([...marked.querySelectorAll("button")].filter(drawn)),
    overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, bar.scrollWidth - bar.clientWidth, s.scrollWidth - s.clientWidth),
  };
})()`;
/** In the page: the marked line under the bar unmarked (as an editor that draws none), or marked again. */
const MARK = (on) => `(() => { const n = [...document.querySelectorAll(${on ? '"[data-was-marked]"' : '".dlv-save-notice"'})]; n.forEach((e) => { e.classList.toggle("dlv-save-notice", ${on}); e.toggleAttribute("data-was-marked", ${!on}); }); return n.length; })()`;
/**
 * In the page, before a save is refused (`saveFailed`): once `__conflict` is set, what that turned away goes through after
 * all, onto a head that is no revision, so the hub answers it as a conflict (instant-autosave-shots.mjs does so).
 */
const CONFLICTS = `(() => {
  const P = Worker.prototype, post = P.postMessage;
  const walk = (o, seen, depth) => {
    if (!o || typeof o !== "object" || depth > 8 || seen.has(o) || ArrayBuffer.isView(o) || o instanceof ArrayBuffer || o instanceof Blob) return;
    seen.add(o);
    for (const k of Object.keys(o)) { if (o[k] === "attachment.upload_refused") o[k] = "attachment.upload"; else if (k === "expect_head" && typeof o[k] === "string") o[k] = "rev_00000000000000000000000000"; else walk(o[k], seen, depth + 1); }
  };
  P.postMessage = function (m, ...rest) { if (window.__conflict) try { walk(m, new WeakSet(), 0); } catch {} return post.call(this, m, ...rest); };
  return true;
})()`;
/** In the page: a PDF's editor stops each time it is asked to write one, once `__stops` is set (its worker's own answer to a crash). */
const STOPS = `(() => {
  const P = Worker.prototype, post = P.postMessage;
  P.postMessage = function (m, ...rest) { if (window.__stops && m?.method === "apply_pdf_ops") return void setTimeout(() => this.onmessage?.({ data: { id: m.id, ok: false, crashed: true } })); return post.call(this, m, ...rest); };
  return true;
})()`;
/** In the page: every Undo and Redo drawn (or in one part of it, `of`), which way its glyph points: 1 as the sprite draws it, -1 turned. */
const POINTS = (of = "body") => `[...document.querySelectorAll(${J(`${of} svg`)})].map((e) => ({ e, is: e.querySelector("use")?.getAttribute("href") })).filter((x) => /^#i-(?:undo|redo)$/.test(x.is ?? "") && x.e.getClientRects().length).map(({ e, is }) => { let x = 1; for (let n = e; n && n.nodeType === 1; n = n.parentElement) { const c = getComputedStyle(n); x *= Math.sign(new DOMMatrix(c.transform).a) * (c.scale === "none" ? 1 : Math.sign(parseFloat(c.scale))); } return [is.slice(3), x]; })`;
/** In the page: a workbook's tabs on the smallest phone, each name's room inside its tab's face, and where the sheet in view stands in the row. */
const TABS = `(() => {
  const row = document.querySelector(${J(`${MAIN} .dlv-sheet-foot .dlv-tabs`)}), b = row.getBoundingClientRect(), R = (v) => Math.round(v * 10) / 10, rtl = getComputedStyle(row).direction === "rtl";
  // (A tab's clear edge may lie under the two pinned at the end; its face may not.)
  const pinned = [...row.querySelectorAll(".dlv-tab-add")].reduce((n, e) => n + e.getBoundingClientRect().width, 0);
  const tabs = [...row.querySelectorAll("[role=tab]")].map((e) => { const r = document.createRange(), x = e.getBoundingClientRect(), c = getComputedStyle(e); r.selectNodeContents(e); const w = r.getBoundingClientRect(); return { name: e.textContent.trim(), on: e.getAttribute("aria-selected") === "true", room: [R(w.left - x.left - parseFloat(c.borderLeftWidth)), R(x.right - parseFloat(c.borderRightWidth) - w.right)], whole: rtl ? x.right <= b.right + 0.6 && x.left >= b.left + pinned - 6.6 : x.left >= b.left - 0.6 && x.right <= b.right - pinned + 6.6 }; });
  // Add sheet and More: whole at the row's end, each pressed where it is drawn, no name showing between them.
  const adds = [...row.querySelectorAll(".dlv-tab-add")].map((e) => { const x = e.getBoundingClientRect(), hit = document.elementFromPoint(x.left + x.width / 2, x.top + x.height / 2); return x.width >= 43.9 && x.left >= b.left - 0.6 && x.right <= b.right + 0.6 && e.contains(hit); });
  return { tabs, adds, run: row.scrollWidth - row.clientWidth, at: R(Math.abs(row.scrollLeft)), scrolled: row.hasAttribute("data-scrolled"), more: row.hasAttribute("data-more"), fades: ["--_s", "--_e"].map((v) => getComputedStyle(row).getPropertyValue(v).trim()), mask: getComputedStyle(row).maskImage, page: [scrollX, scrollY] };
})()`;
/** In the page: a workbook's conflict on a phone on its side: its line, its words and pills, and how many rows of the sheet are whole under it. */
const SIDELINE = `(() => {
  const s = document.querySelector(${J(MAIN)}), n = s.querySelector(".dlv-office-conflict"), row = n.getBoundingClientRect(), R = (v) => Math.round(v * 10) / 10, rtl = getComputedStyle(n).direction === "rtl", r = document.createRange();
  r.selectNodeContents(n.querySelector(":scope > span"));
  const ink = [...r.getClientRects()], at = [...n.querySelectorAll("button")].map((e) => { const b = e.getBoundingClientRect(), k = parseFloat(getComputedStyle(e).borderTopWidth); return { l: b.left + k, r: b.right - k, h: b.height - 2 * k, target: b.height, t: b.top, b: b.bottom }; }).sort((x, y) => x.l - y.l);
  const wrap = s.querySelector(".dlv-grid-wrap").getBoundingClientRect(), head = s.querySelector(".dlv-grid thead").getBoundingClientRect().bottom;
  const words = { l: Math.min(...ink.map((b) => b.left)), r: Math.max(...ink.map((b) => b.right)), t: Math.min(...ink.map((b) => b.top)), b: Math.max(...ink.map((b) => b.bottom)) };
  return { rtl, h: R(row.height), lines: new Set(ink.map((b) => Math.round(b.top))).size, inside: words.l >= row.left && words.r <= row.right && words.t >= row.top - 0.6 && words.b <= row.bottom + 0.6 && at.every((b) => b.t >= row.top - 0.6 && b.b <= row.bottom + 0.6), clear: R(rtl ? words.l - at[1].r : at[0].l - words.r), apart: R(at[1].l - at[0].r), faces: at.map((b) => R(b.h)), targets: at.map((b) => R(b.target)), end: R(rtl ? at[0].l - row.left : row.right - at[1].r), rows: [...s.querySelectorAll(".dlv-grid tbody tr")].filter((e) => { const b = e.getBoundingClientRect(); return b.top >= head - 0.6 && b.bottom <= wrap.bottom + 0.6; }).length, overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, s.scrollWidth - s.clientWidth, n.scrollWidth - n.clientWidth) };
})()`;
/** In the page: everything the marked line scrolls away with, scrolled; then whether its words, and which of its buttons,
 *  are still seen (their middle under the bar), and the bar's name slot: its state word, what lies over what in it, and whether it ends before the tools. */
const SCROLLED = `(async () => {
  const s = document.querySelector(${J(MAIN)}), bar = s.querySelector(":scope > .dlv-bar"), line = s.querySelector(".dlv-save-notice"), moved = [];
  for (let e = line.parentElement; e && e !== s; e = e.parentElement) if (/auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 1) { e.scrollTop = 500; moved.push(e.className); }
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const foot = bar.getBoundingClientRect().bottom, save = bar.querySelector(".dlv-save"), R = (v) => Math.round(v * 10) / 10, drawn = (e) => e.getClientRects().length > 0 && e.getBoundingClientRect().width > 2;
  const held = [...bar.querySelector("[data-slot=left]").children].filter(drawn).map((e) => ({ is: e.className, l: e.getBoundingClientRect().left, r: e.getBoundingClientRect().right, t: e.getBoundingClientRect().top, b: e.getBoundingClientRect().bottom })).sort((a, b) => a.l - b.l), center = bar.querySelector("[data-slot=center]"), rtl = getComputedStyle(bar).direction === "rtl";
  const seen = (all) => [...all].filter((e) => { const b = e.getBoundingClientRect(); return (b.top + b.bottom) / 2 > foot; }).map((e) => e.textContent.trim());
  return { moved, words: seen(line.querySelectorAll(":scope > span:first-child")), acts: seen(line.querySelectorAll("button")), save: { said: save.textContent.trim(), drawn: drawn(save), whole: save.scrollWidth <= save.clientWidth + 1 },
    over: held.filter((x, i) => held.slice(0, i).some((y) => x.l < y.r - 0.6 && x.t < y.b - 0.6 && y.t < x.b - 0.6)).map((x) => x.is), clear: !center.querySelector("button") || (rtl ? held[0].l >= center.getBoundingClientRect().right - 0.6 : Math.max(...held.map((x) => x.r)) <= center.getBoundingClientRect().left + 0.6), name: R(bar.querySelector(".dlv-title").getBoundingClientRect().width), overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, bar.scrollWidth - bar.clientWidth) };
})()`;
/** In the page: an upload held open for good, none of it sent to the hub. */
const HOLD_UPLOADS = `(() => {
  const P = Worker.prototype, post = P.postMessage;
  const asks = (o, seen, depth) => !!o && typeof o === "object" && depth < 9 && !seen.has(o) && !ArrayBuffer.isView(o) && !(o instanceof ArrayBuffer) && !(o instanceof Blob) && (seen.add(o), Object.values(o).some((v) => v === "attachment.upload" || asks(v, seen, depth + 1)));
  P.postMessage = function (m, ...rest) { if (asks(m, new WeakSet(), 0)) return; return post.call(this, m, ...rest); };
  return true;
})()`;
/** In the page: a revised workbook picked in More's Upload revised file. */
const UPLOAD = `(() => { const i = document.querySelector(${J(`${MAIN} > input[type=file]`)}), dt = new DataTransfer(); dt.items.add(new File(["PK revised"], "Q4 budget, revised.xlsx", { type: i.accept.split(",").find((x) => x.includes("/")) ?? "" })); i.files = dt.files; i.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`;
/** In the page: a Find's count whose first figure does not stand left of its last (`1 / 75`, never `75 / 1`). */
const COUNTS = `(() => {
  const bad = [];
  let seen = 0;
  for (const e of document.querySelectorAll(".dlv-docfind-count, .dlv-ss-find-n, .dlv-sp-find-n")) {
    const words = e.textContent.trim();
    if (!e.getClientRects().length || !/^\\d+ \\/ \\d+$/.test(words)) continue;
    seen++;
    const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), at = [];
    for (let t; (t = walk.nextNode()); ) for (let i = 0; i < t.length; i++) if (/\\d/.test(t.data[i])) { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); at.push(r.getBoundingClientRect().left); }
    if (!(at[0] < at.at(-1))) bad.push("a count read backwards: " + words);
  }
  return { bad, seen };
})()`;
/** What scrolls or plays under the keys, by view: what takes them, what shows it, and `edge` where only its start is bare. */
const STAGES = {
  code: [".dla-code-host", ".dla-code-host"], "text-more": [".dla-plain", ".dla-plain"], "text-overlay": [".dlo .dla-plain", ".dlo .dla-plain"],
  csv: [".dla-grid", ".dla-grid"], pdf: [".dla-pdf-view", ".dla-pdf-view", "edge"], audio: [".dla-media-a", ".dla-track"],
};
/** What the keys are walked over: the bar's own buttons, a strip, a panel's rails, both tracks, a PDF's bars and its rail's
 *  tabs, a film's notes, both Finds, Sheets' filter and their buttons; and the buttons outside the bar: a proposal's strip
 *  and Compare's foot, an archived file's banner, the drafts' tray, a note's composer, the card of a file not drawn, a
 *  PDF's signature sheet and its field's. */
const BAR = `${MAIN} .dlv-bar :is(.dlv-icon-btn, .dlv-btn)`;
const TOOLS = `${BAR}, ${MAIN} .dlv-tool, ${MAIN} .dla-tool, ${MAIN} .dlv-filter-btn`;
const PDF_BAR = `${MAIN} .pdfe-bar :is(.pdfe-tool, .pdfe-chip, .pdfe-swatch, .pdfe-size-pick select)`;
const WALKED = {
  docx: TOOLS, xlsx: TOOLS, "pptx-colour": TOOLS, pdf: TOOLS, "md-preview-source": TOOLS, "diff-unified-split": TOOLS,
  "pdf-edit": PDF_BAR, "pdf-edit-text": PDF_BAR, "pdf-page-chosen": `${MAIN} .pdfe-thumb[data-chosen] .pdfe-mini`,
  // (A list is walked apart: a chosen one is told from the plain ones of its own kind.)
  "pdf-rail": [`${MAIN} .pdfe-rail-tabs .pdfe-chip`, `${MAIN} .pdfe-rail .pdfe-outline-go`],
  "film-note-chosen": [BAR, `${MAIN} .dla-review-chip`],
  "xlsx-rev-1": `${MAIN} .dlv-bar .dlv-head-btn`,
  // A phone's Find is the bar's (`.dlv-mfind`), its Replace row at the foot.
  "docx-find": ".dlv-docfind .dlv-tool, .dlv-mfind :is(.dlv-tool, .dlv-btn)", "xlsx-find": ".dlv-ss-find :is(.dlv-tool, .dlv-btn), .dlv-mfind :is(.dlv-tool, .dlv-btn)", "pptx-find": ".dlv-sp-find .dlv-tool, .dlv-mfind :is(.dlv-tool, .dlv-btn)",
  "xlsx-filter": ".dlv-filter-pop :is(.dlv-link, .dlv-btn, input[type=checkbox])",
  "picture-not-loaded": `${MAIN} .dlv-fallback .dlv-btn`,
  "pdf-signature": ".pdfe-dialog-foot .dlv-btn", "pdf-form-list": ".pdfe-fsheet .dlv-btn",
  "xlsx-proposal": `${MAIN} .dlv-banner.dlv-proposal .dlv-btn`, "xlsx-decide": `${MAIN} .dlv-decide .dlv-btn, ${MAIN} .dlv-step-pill`,
  "md-archived": `${MAIN} .dlv-banner.dlv-archived .dlv-btn`, "md-tray": `${MAIN} .dlv-tray-foot .dlv-btn`,
  "md-note": `${MAIN} .dlv-notes .dlv-compose-acts .dlv-btn`,
};
/** The primary or chosen one a view is walked for: never passed over without a word. */
const HELD = { "pptx-colour": /^Present$/, "docx-find": /^Toggle replace$/, "xlsx-find": /^All sheets$/, "pptx-find": /^Show replace$/, "pdf-edit": /^Select$/, "pdf-edit-text": /^Text box$/, "pdf-rail": /^Outline$/, "film-note-chosen": /^Note 1 at /, "picture-not-loaded": /./, "pdf-signature": /^Use signature$/, "pdf-form-list": /^Done$/, "xlsx-proposal": /^Accept$/, "xlsx-decide": /^Accept$/, "md-tray": /^Send/, "md-note": /^Add note$/ };
/** With PILL_SHOTS, the keys' place close up: each one's row, the keys on it. */
const CLOSE = {
  docx: { find: `${BAR}[aria-label="Find in file"]`, notes: `${MAIN} .dlv-notes-btn` },
  xlsx: { back: `${MAIN} .dlv-bar .dlv-close`, download: `${MAIN} .dlv-download-btn`, compare: `${MAIN} .dlv-compare-btn`, more: `${MAIN} [aria-label="More"]` },
  "pptx-colour": { present: `${MAIN} .dlv-sp-present-btn` },
  "xlsx-rev-1": { edit: `${MAIN} .dlv-bar .dlv-head-btn` },
  "pdf-page-chosen": { turn: `${MAIN} .pdfe-thumb[data-chosen] .pdfe-mini` },
  "docx-find": { "phone-replace": ".dlv-mfind-foot .dlv-mfind-act", replace: ".dlv-docfind .dlv-docfind-act", case: ".dlv-docfind .dlv-docfind-case" },
  "xlsx-find": { "phone-replace": ".dlv-mfind-foot .dlv-mfind-act", replace: ".dlv-ss-find .dlv-ss-find-act:not(:disabled)", option: '.dlv-ss-find [aria-label="Entire cell"]', chosen: '.dlv-ss-find [role=radio][aria-checked="true"]' },
  "pptx-find": { "phone-replace": ".dlv-mfind-foot .dlv-mfind-act", replace: ".dlv-sp-find .dlv-sp-find-btn", case: ".dlv-sp-find .dlv-sp-case" },
  "pdf-edit": { tool: `${MAIN} .pdfe-bar [aria-label="Draw"]`, pressed: `${MAIN} .pdfe-bar .pdfe-tool[aria-pressed="true"]` },
  "pdf-edit-text": { size: `${MAIN} .pdfe-size-pick select`, swatch: `${MAIN} .pdfe-swatch`, align: `${MAIN} .pdfe-sub .pdfe-chip[aria-checked="true"]` },
  "pdf-rail": { tab: `${MAIN} .pdfe-rail-tabs .pdfe-chip[aria-selected="true"]`, row: `${MAIN} .pdfe-outline-go` },
  "film-note-chosen": { chosen: `${MAIN} .dla-review-chip[data-selected]`, chip: `${MAIN} .dla-review-chip:not([data-selected])` },
  "picture-not-loaded": { primary: `${MAIN} .dlv-fallback .dlv-btn.is-primary` },
  "pdf-signature": { cancel: ".pdfe-dialog-foot .dlv-btn:not(.is-primary):not(:disabled)", use: ".pdfe-dialog-foot .dlv-btn.is-primary" },
  "pdf-form-list": { done: ".pdfe-fsheet .dlv-btn.is-primary" },
  "xlsx-proposal": { reject: `${MAIN} .dlv-proposal-actions .dlv-btn:not(.is-primary)`, accept: `${MAIN} .dlv-proposal-actions .dlv-btn.is-primary` },
  "xlsx-decide": { reject: `${MAIN} .dlv-decide .dlv-btn:not(.is-primary)`, accept: `${MAIN} .dlv-decide .dlv-btn.is-primary` },
  "md-archived": { restore: `${MAIN} .dlv-archived .dlv-btn` },
  "md-tray": { send: `${MAIN} .dlv-tray-foot .dlv-btn.is-primary` },
  "md-note": { add: `${MAIN} .dlv-notes .dlv-compose-acts .dlv-btn` },
};

const DEVICES = [
  { name: "a mouse at 1440×900", id: "desktop", width: 1440, height: 900 },
  { name: "a finger at 834×1194", id: "tablet", width: 834, height: 1194, touch: true },
  { name: "a finger at 390×844", id: "phone", width: 390, height: 844, touch: true },
  // Right to left: what has a side of its own (a track's first half, a strip's start and end), and both Finds.
  { name: "a mouse at 1440×900, right to left", id: "desktop-rtl", width: 1440, height: 900, rtl: true, only: ["docx", "xlsx", "md-preview-source", "docx-find", "xlsx-find", "pptx-find"] },
  { name: "a finger at 834×1194, right to left", id: "tablet-rtl", width: 834, height: 1194, touch: true, rtl: true, only: ["docx", "xlsx", "md-preview-source", "docx-find", "xlsx-find", "pptx-find"] },
  { name: "a finger at 390×844, right to left", id: "phone-rtl", width: 390, height: 844, touch: true, rtl: true, only: ["docx", "xlsx", "md-preview-source"], least: 1 },
  // A desktop window drawn in to a phone's width: the phone's layout, a mouse's faces.
  { name: "a mouse at 390×844", id: "narrow", width: 390, height: 844, only: ["docx", "pdf-signature", "md-preview-source", "diff-unified-split", "audio", "pptx-colour", "xlsx-filter"] },
];

for (const d of DEVICES) {
  test(`with ${d.name}: every control's face shows on what is behind it, in Dark and in Light`, { skip, timeout: 600_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept } = await import("./deliverables-seed.mjs");
    const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
    const app = await openApp({ width: 1440, height: 900, hover: !d.touch, signal: t.signal });
    try {
      const w = await seedShowcase(app.hub, { log: () => {} });
      const keep = (name, mime, bytes) => registerKept(app.hub, { project: w.project, thread: w.thread, name, mime, bytes: Buffer.from(bytes) });
      const pdfs = forms();
      const line = "The Gulf opens first, on the second Monday of the quarter, and each region after it when its checks are done.\n\n";
      const files = {
        ...Object.fromEntries(Object.entries(w.files).map(([k, f]) => [k, f.deliverable])),
        form: keep("Application form.pdf", "application/pdf", pdfs.form),
        w9: keep("Taxpayer details.pdf", "application/pdf", pdfs.w9),
        big: keep("Field notes.md", "text/markdown", `# Field notes\n\n${line.repeat(Math.ceil((1.1 * 2 ** 20) / line.length))}`),
        broken: keep("Key art, cut short.png", "image/png", "\u0089PNG\r\n\u001a\n cut short"),
        log: keep("Import run.txt", "text/plain", line.repeat(Math.ceil((9 * 2 ** 20) / line.length))),
        diff: keep("pricing.diff", "text/x-diff", "--- a/pricing.ts\n+++ b/pricing.ts\n@@ -1,3 +1,3 @@\n export const seat = 12;\n-export const team = 40;\n+export const team = 38;\n export const floor = 3;\n"),
      };
      const plan = (name) => keep(name, "text/markdown", "# Regional plan\n\nThe Gulf opens first, on the second Monday of the quarter.\n");
      Object.assign(files, { archived: plan("Regional plan, last year.md"), drafted: plan("Regional plan.md") });
      cmd(app.hub, "deliverable.archive", { deliverable: files.archived, archived: true });
      cmd(app.hub, "deliverable.note_add", { deliverable: files.drafted, selector: { kind: "whole" }, body: "Name the second region too.", send: false });
      const film = app.hub && w.files.mp4;
      if (film) for (const [i, s] of [500_000, 2_000_000].entries()) cmd(app.hub, "deliverable.note_add", { deliverable: film.deliverable, revision: film.head ?? film.revision, selector: { kind: "time", start_us: s }, body: `Hold this frame longer (${i + 1}).`, send: true }, w.thread);

      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: !!d.touch });
      await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      const shown = (sel) => `[...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length)`;
      const named = (sel, text) => `[...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length && ((x.getAttribute("aria-label") ?? "") === ${J(text)} || x.textContent.trim() === ${J(text)}))`;
      // The page's own press, by a mouse or a finger: what opens a paragraph's box is a pointer's, never `click()`.
      const press = async (expr) => {
        await app.until(`!!(${expr})`, 10_000);
        const p = await app.run(`(() => { const e = ${expr}; e.scrollIntoView({ block: "center", inline: "nearest" }); const r = e.getBoundingClientRect(); return { x: Math.round(r.left + Math.min(r.width / 2, 120)), y: Math.round(r.top + r.height / 2) }; })()`);
        if (d.touch) { await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] }); await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); }
        else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
      };
      const click = async (expr) => { await app.until(`!!(${expr})`, 10_000); await app.run(`(${expr}).click(), true`); };
      const still = () => app.run(`new Promise((done) => { let n = 0; const tick = () => { const moving = document.getAnimations().some((a) => a.playState === "running" && a.effect?.getComputedTiming().iterations !== Infinity); n = moving ? 0 : n + 1; n > 6 ? done(true) : requestAnimationFrame(tick); }; requestAnimationFrame(tick); setTimeout(() => done(false), 4000); })`);
      const open = async (id, ready) => {
        await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
        await app.until(`!document.querySelector(${J(MAIN)})`, 10_000).catch(() => {});
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
        await app.until(`!!document.querySelector(${J(`${MAIN} ${ready}`)})`, 45_000);
      };
      const edit = async () => { await click(shown(`${MAIN} .pdfe-toggle`)); await app.until(`!!(${shown(".pdfe-bar")})`, 20_000); };
      // A Find's words (Replace, Replace all) are off until there is a match: something is typed, and both are there.
      const type = async (sel, text) => { await app.until(`!!(${shown(sel)})`, 8_000); await app.run(`(${shown(sel)}).focus(), true`); await app.send("Input.insertText", { text }); };
      const matched = (sel) => app.until(`(() => { const b = [...document.querySelectorAll(${J(sel)})].filter((x) => x.getClientRects().length); return b.length === 2 && b.every((x) => !x.disabled); })()`, 8_000);
      /** The file's own Find, by the bar's button or its More, `q` typed in it, and Replace out: a phone's is always. */
      const find = async (q, input, more, words) => {
        if (await app.run(`!!(${shown(`${MAIN} .dlv-find-btn`)})`)) await click(shown(`${MAIN} .dlv-find-btn`));
        else { await click(shown(`${MAIN} [aria-label="More"]`)); await click(named("[role=menu] [role^=menuitem]", "Find in file")); }
        if (d.id === "phone") { await type(".dlv-mfind-top .dlv-mfind-input", q); await matched(".dlv-mfind-foot .dlv-mfind-act"); return; }
        await type(input, q);
        if (more) await click(shown(more));
        await matched(words);
      };
      /** The workbook's proposal in view, by the bar's one pill (a phone's Version history): its decisions in the strip under the bar. */
      const proposal = async () => { await open(files.xlsx, ".dlv-grid td"); if (d.id.startsWith("phone")) await pickRevision(app, "Proposed"); else await click(shown(`${MAIN} .dlv-bar .dlv-proposal-pill`)); await app.until(`!!(${shown(`${MAIN} .dlv-banner.dlv-proposal .dlv-btn.is-primary`)}) && !!(${shown(`${MAIN} .dlv-grid td`)})`, 30_000); };
      const NOTE = `${MAIN} .dlv-notes .dlv-compose-box textarea`;
      const VIEWS = [
        ["docx", () => open(files.docx, ".dlv-office-doc .dlv-para")],
        ["xlsx", () => open(files.xlsx, ".dlv-grid td")],
        ["pptx", () => open(files.pptx, ".dlv-od-slide")],
        ["pdf", () => open(files.pdf, ".dla-pdf-canvas")],
        ["pdf-edit", async () => { await open(files.pdf, ".dla-pdf-canvas"); await edit(); }],
        ["pdf-edit-text", async () => { await open(files.pdf, ".dla-pdf-canvas"); await edit(); await click(named(".pdfe-bar button", "Text box")); await app.until(`!!(${shown(".pdfe-size-pick select")}) && !!(${shown(".pdfe-swatch")})`, 8_000); }],
        ["pdf-signature", async () => { await open(files.pdf, ".dla-pdf-canvas"); await edit(); await click(named(".pdfe-bar button", "Sign")); if (!(await app.run(`!!(${shown(".pdfe-dialog")})`))) await click(`[...document.querySelectorAll(".pdfe-sub button")].find((b) => b.getClientRects().length && /signature|draw|sign/i.test((b.getAttribute("aria-label") ?? "") + b.textContent))`).catch(() => {}); await click(named(".pdfe-dialog [role=tab]", "Type")); await app.until(`!!(${shown(".pdfe-type-field input")})`, 5_000); await app.run(`(${shown(".pdfe-type-field input")}).focus(), true`); await app.send("Input.insertText", { text: "Noor Haddad" }); }],
        ["pdf-rail", async () => { await open(files.form, ".dla-pdf-canvas"); if (!(await app.run(`!!(${shown(".pdfe-rail-tabs")})`))) await click(shown(`${MAIN} .pdfe-rail-toggle`)); await click(named(".pdfe-rail-tabs button", "Outline")); }, "desktop tablet"],
        ["pdf-organizer", async () => { await open(files.pdf, ".dla-pdf-canvas"); await edit(); await click(`[...document.querySelectorAll(".pdfe-bar button")].find((b) => /page/i.test(b.getAttribute("aria-label") ?? "") && b.hasAttribute("aria-pressed"))`); await app.until(`!!(${shown(".pdfe-organizer .pdfe-thumb-tools")})`, 8_000); }],
        ["pdf-form-list", async () => { await open(files.w9, ".dla-pdf-canvas"); await edit(); await click(named(".pdfe-bar button", "Fill form")); await app.until(`!!document.querySelector('[data-field="state"]')`, 20_000); await press(`document.querySelector('[data-field="state"]')`); await app.until(`!!(${shown(".pdfe-fsheet select")})`, 8_000); }, "phone"],
        ["pdf-page-chosen", async () => { await open(files.pdf, ".dla-pdf-canvas"); await edit(); await click(named(".pdfe-bar button", "Pages")); await click(shown(".pdfe-organizer .pdfe-thumb-check input")); await app.until(`!!document.querySelector(".pdfe-thumb[data-chosen]")`, 8_000); }],
        ["md", () => open(files.md, ".dla-md-body")],
        ["code", async () => { await open(files.ts, ".dla-code-host"); await app.until(`!!document.querySelector(".dla-code-host>diffs-container")?.shadowRoot?.querySelector("[data-line]")`, 20_000); }],
        ["md-preview-source", async () => { await open(files.big, ".dla-seg"); }],
        ["diff-unified-split", () => open(files.diff, ".dla-seg")],
        ["text-more", () => open(files.log, ".dla-more")],
        ["csv", () => open(files.csv, ".dla-grid-c")],
        ["picture", () => open(files.png, ".dla-tools")],
        ["picture-not-loaded", () => open(files.broken, ".dlv-fallback .dlv-btn.is-primary")],
        ["audio", () => open(files.mp3, ".dla-rate select")],
        ["film-note-chosen", async () => { await open(files.mp4, ".dla-review-chip"); await click(shown(".dla-review-chip")); await app.until(`!!document.querySelector(".dla-review-chip[data-selected]")`, 8_000); }],
        ["docx-link", async () => { await open(files.docx, ".dlv-office-doc .dlv-para"); await press(`document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})[2]`); await app.until(`!!document.querySelector("textarea.dlv-office-edit")`, 4_000).catch(async () => { await press(`document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})[2]`); await app.until(`!!document.querySelector("textarea.dlv-office-edit")`, 8_000); }); await app.run(`(() => { const t = document.querySelector("textarea.dlv-office-edit"); t.focus(); t.setSelectionRange(0, 7); t.dispatchEvent(new Event("select", { bubbles: true })); return true; })()`); await click(`document.querySelector(${J(`${MAIN} .dlv-docs-linktool`)})`); await app.until(`!!(${shown(".dlv-doclink-input")})`, 8_000); await app.run(`(document.querySelector(".dlv-doclink-input").focus(), true)`); await app.send("Input.insertText", { text: "not a link" }); await app.until(`document.querySelector(".dlv-doclink-input").getAttribute("aria-invalid") === "true"`, 5_000); }, "desktop phone"],
        ["pptx-colour", async () => { await open(files.pptx, ".dlv-od-film .dlv-film"); await app.run(`document.querySelectorAll(${J(`${MAIN} .dlv-od-film .dlv-film`)})[2].click(), true`); await click(`[...document.querySelectorAll(${J(`${MAIN} .dlv-od-hit`)})].at(-1)`); await app.until(`!!(${shown(".dlv-od-panel .dlv-od-hex")})`, 10_000); await app.run(`(() => { const e = ${shown(".dlv-od-panel .dlv-od-hex")}; e.scrollIntoView({ block: "center", inline: "center" }); e.focus(); e.value = "NOTRED"; e.dispatchEvent(new Event("input", { bubbles: true })); e.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`); await app.until(`(${shown(".dlv-od-panel .dlv-od-hex")}).getAttribute("aria-invalid") === "true"`, 5_000); }],
        ["xlsx-rev-1", async () => { await open(files.xlsx, ".dlv-grid td"); await pickRevision(app, "Rev 1"); await app.until(d.id.startsWith("phone") ? `/^Rev 1 of /.test(document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev`)})?.textContent ?? "")` : `!!(${shown(`${MAIN} .dlv-bar .dlv-head-btn`)})`, 10_000); }],
        ["xlsx-proposal", () => proposal()],
        ["xlsx-decide", async () => { await proposal(); await click(named(`${MAIN} .dlv-proposal-actions .dlv-btn`, "Compare")); await app.until(`!!(${shown(`${MAIN} .dlv-decide .dlv-btn.is-primary`)}) && !!(${shown(`${MAIN} .dlv-grid td`)})`, 30_000); }, "desktop tablet"],
        ["md-archived", () => open(files.archived, ".dlv-banner.dlv-archived .dlv-btn")],
        ["md-tray", () => open(files.drafted, ".dlv-tray-foot .dlv-btn.is-primary")],
        ["md-note", async () => { await open(files.md, ".dla-md-body"); if (!(await app.run(`!!(${shown(NOTE)})`))) await click(shown(`${MAIN} .dlv-notes-btn`)); await type(NOTE, "Say which region is second."); await app.until(`!!(${shown(`${MAIN} .dlv-notes .dlv-compose-acts .dlv-btn:not(:disabled)`)})`, 5_000); }],
        ["docx-find", async () => { await open(files.docx, ".dlv-office-doc .dlv-para"); await find("the", ".dlv-docfind .dlv-docfind-input", ".dlv-docfind .dlv-docfind-more", ".dlv-docfind .dlv-docfind-act"); }],
        // (A phone's has its scope in a menu: the panel's radios are a wider surface's.)
        ["xlsx-find", async () => { await open(files.xlsx, ".dlv-grid td"); await find("a", ".dlv-ss-find .dlv-ss-find-q", null, ".dlv-ss-find .dlv-ss-find-act"); }],
        ["pptx-find", async () => { await open(files.pptx, ".dlv-od-slide"); await find("e", ".dlv-sp-find .dlv-sp-find-input", '.dlv-sp-find [aria-label="Show replace"]', ".dlv-sp-find .dlv-sp-find-btn"); }],
        ["xlsx-filter", async () => { await open(files.xlsx, ".dlv-filter-btn"); await click(`[...document.querySelectorAll(${J(`${MAIN} .dlv-filter-btn`)})].at(-1)`); await app.until(`!!(${shown(".dlv-filter-pop")})`, 8_000); }],
        // Last: a file over the page stays there until the page is loaded again.
        ["text-overlay", async () => { await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`); await app.until(`!document.querySelector(${J(MAIN)})`, 10_000); await app.run(`__pill.canvas.overlay({ bytes: btoa(${J("The Gulf opens first, on the second Monday of the quarter.\n")}.repeat(40000)), mime: "text/plain", name: "Import run, over the page.txt" }).then(() => true)`); await app.until(`!!(${shown(".dlo .dla-plain")})`, 30_000); }],
      ].filter(([view, , on]) => (d.only ? d.only.includes(view) : !on || on.includes(d.id)));

      /** With PILL_SHOTS: the band of the screen round one control, `keys` on it or as it stands. */
      const closeUp = async (name, mode, sel, keys = false) => {
        const at = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length && !x.disabled); if (!e) return null; if (${keys}) { e.scrollIntoView({ block: "nearest", inline: "nearest" }); e.focus({ focusVisible: true }); } const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
        if (!at) return;
        await app.run("new Promise((r) => setTimeout(() => r(true), 200))");
        const width = Math.min(d.width, 560), height = 160;
        const clip = { x: Math.max(0, Math.min(d.width - width, at.x - width / 2)), y: Math.max(0, Math.min(d.height - height, at.y - height / 2)), width, height, scale: 1 };
        const { data } = await app.send("Page.captureScreenshot", { format: "webp", quality: 90, clip });
        writeFileSync(join(SHOTS, `${name}-${d.id}-${mode}.webp`), Buffer.from(data, "base64"));
      };
      /** The tone most painted of what is in sight of `sel` (its first 8px across, `edge`), read off the screen itself. */
      const painted = async (sel, edge) => {
        const clip = await app.run(`(() => { const b = (${shown(sel)}).getBoundingClientRect(), x = Math.max(0, b.left) + ${edge ? 1 : 0}, y = Math.max(0, b.top) + ${edge ? 1 : 0}; return { x, y, width: Math.min(${edge ? 8 : 320}, innerWidth - x, b.right - x), height: Math.min(160, innerHeight - y, b.bottom - y), scale: 1 }; })()`);
        const { data } = await app.send("Page.captureScreenshot", { format: "png", clip });
        return app.run(`(async () => { const i = await createImageBitmap(new Blob([Uint8Array.from(atob(${J(data)}), (c) => c.charCodeAt(0))], { type: "image/png" })); const c = new OffscreenCanvas(i.width, i.height).getContext("2d"); c.drawImage(i, 0, 0); const p = c.getImageData(0, 0, i.width, i.height).data, n = new Map(); for (let k = 0; k < p.length; k += 4) { const t = p[k] + "," + p[k + 1] + "," + p[k + 2]; n.set(t, (n.get(t) ?? 0) + 1); } return [...n].sort((a, b) => b[1] - a[1])[0][0].split(",").map(Number); })()`);
      };
      const wrong = [];
      let seen = { fields: 0, painted: 0, on: 0 }, keyed = 0, quiet = 0, tracks = 0, counts = 0, plates = 0, pointed = 0;
      for (const mode of ["dark", "light"]) {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await app.send("Page.reload", {});
        await app.until(`typeof __pill !== "undefined" && document.documentElement.dataset.mode === ${J(mode === "dark" ? "ink" : "paper")} && !!document.querySelector(".col, .main")`, 30_000);
        if (d.rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
        for (const [view, go] of VIEWS) {
          const opened = await go().then(() => true, (e) => (wrong.push(`${view}, ${mode}: could not be opened: ${String(e.message).slice(0, 300)}`), false));
          await app.run("document.fonts.ready.then(() => true)");
          await still();
          const r = opened ? await app.run(FACES) : { bad: [], seen: { fields: 0, painted: 0, on: 0 } };
          if (SHOTS) { const { data } = await app.send("Page.captureScreenshot", { format: "webp", quality: 86 }); writeFileSync(join(SHOTS, `${view}-${d.id}-${mode}.webp`), Buffer.from(data, "base64")); }
          seen = { fields: seen.fields + r.seen.fields, painted: seen.painted + r.seen.painted, on: seen.on + r.seen.on };
          for (const b of [...r.bad, ...(opened ? await app.run(SEATED) : [])]) wrong.push(`${view}, ${mode}: ${b}`);
          // The side a track's and a strip's rules read is the page's: never left to right without a word.
          if (opened && d.rtl) {
            const ways = await app.run(`[...document.querySelectorAll(".dla-seg, .dlv-office-viewswitch, .dlv [data-strip], .dlv-docfind, .dlv-ss-find, .dlv-sp-find")].filter((e) => e.getClientRects().length).map((e) => [e.className, getComputedStyle(e).direction, e.matches(".dla-seg, .dlv-office-viewswitch")])`);
            tracks += ways.filter((x) => x[2]).length;
            if (!ways.length || ways.some((x) => x[1] !== "rtl")) wrong.push(`${view}, ${mode}: not drawn right to left: ${J(ways)}`);
            const read = await app.run(COUNTS);
            counts += read.seen;
            for (const b of read.bad) wrong.push(`${view}, ${mode}: ${b}`);
          }
          // A phone's bar with a proposal waiting: the pill is folded into Version history, whose button says one waits,
          // and there is room for all of the stem over it; an older revision's longer words are under it.
          if (opened && d.id === "phone" && (view === "xlsx-rev-1" || view === "xlsx")) {
            const n = await app.run(NAMED);
            t.diagnostic(`${view}, ${mode}: ${n.letters} of ${n.of} letters of the name, in ${n.width}px`);
            if (n.letters < (view === "xlsx" ? n.of : 6)) wrong.push(`${view}, ${mode}: the name shows ${n.letters} of its first letters, in ${n.width}px`);
            for (const o of n.over) wrong.push(`${view}, ${mode}: ${o}`);
            const p = await app.run(BARE);
            if (p.pill || !p.listed) wrong.push(`${view}, ${mode}: the proposal's pill, listed in Version history, is drawn too: ${J(p)}`);
            if (!/, 1 proposal waiting$/.test(p.rev ?? "")) wrong.push(`${view}, ${mode}: the revision's button does not say a proposal waits: ${p.rev}`);
          }
          if (opened && d.id.startsWith("phone") && view === "xlsx") {
            const w = await app.run(WORDS);
            t.diagnostic(`${d.id}, ${mode}: ${w.out.map((x) => `${x.word} ${x.gap}px from what is before it`).join(", ")}`);
            if (!w.same) wrong.push(`${view}, ${mode}: the state word was not put back`);
            for (const x of w.out) if (x.rtl !== !!d.rtl || !x.drawn || x.gap < 1.9 || x.gap > 8.5) wrong.push(`${view}, ${mode}: ${x.word} on the second line, whole, right after what is before it: ${J(x)}`);
          }
          if (opened && mode === "light") for (const [what, sel, part] of STEPS[`${view} ${d.id}`] ?? []) {
            await app.run("new Promise((r) => setTimeout(() => r(true), 200))");
            const at = await app.run(FILL(sel)), step = await app.run(STEP(part));
            if (!at || at.fill.some((v, i) => Math.abs(v - step[i]) > 1)) wrong.push(`${view}, ${mode}: ${what} is ${at?.fill}, not the ${part}% step (${step})`);
          }
          if (opened && d.touch) {
            const p = await app.run(PLATES);
            plates += p.seen;
            for (const b of p.bad) wrong.push(`${view}, ${mode}: ${b}`);
          }
          if (opened && STAGES[view]) {
            const [takes, shows, edge] = STAGES[view], wait = () => app.run("new Promise((r) => setTimeout(() => r(true), 200))");
            await app.run("(document.activeElement?.blur?.(), true)");
            await wait();
            const rest = await painted(shows, edge);
            for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
            const on = await app.run(`(() => { const e = ${shown(takes)}; e.focus({ preventScroll: true, focusVisible: true }); return e.matches(":focus-visible"); })()`);
            await wait();
            const now = await painted(shows, edge);
            if (SHOTS) { const { data } = await app.send("Page.captureScreenshot", { format: "webp", quality: 86 }); writeFileSync(join(SHOTS, `${view}-stage-keys-${d.id}-${mode}.webp`), Buffer.from(data, "base64")); }
            if (!on) wrong.push(`${view}, ${mode}: ${takes} never took the keys`);
            if (Math.max(...now.map((v, i) => Math.abs(v - rest[i]))) < 8) wrong.push(`${view}, ${mode}: the keys on ${takes} do not show on ${shows}: ${rest} then ${now}`);
          }
          // Present, pointed at (a mouse's) and held (either's: `:active` by the mouse's button is a finger's too).
          if (opened && view === "pptx-colour") {
            const sel = `${MAIN} .dlv-sp-present-btn`, mouse = (type, p) => app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
            const settle = () => app.run("new Promise((r) => setTimeout(() => r(true), 200))"), off = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
            await app.run(`([...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length)?.scrollIntoView({ block: "nearest", inline: "center" }), true)`);
            await settle();
            const rest = await app.run(FILL(sel)), tool = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(sel)})); return s.color.match(/[\\d.]+/g).slice(0, 3).map(Number); })()`);
            await mouse("mouseMoved", rest);
            await settle();
            const over = await app.run(FILL(sel));
            if (SHOTS && !d.touch) await closeUp(`${view}-pointed-present`, mode, sel);
            await mouse("mousePressed", rest);
            await settle();
            const down = await app.run(FILL(sel));
            if (SHOTS) await closeUp(`${view}-held-present`, mode, sel);
            await mouse("mouseMoved", { x: 1, y: 1 });
            await mouse("mouseReleased", { x: 1, y: 1 });
            const said = `${view}, ${mode}: Present`;
            if (!d.touch && !over.on) wrong.push(`${said}: was not pointed at`);
            if (!d.touch && off(rest.fill, over.fill) < 6) wrong.push(`${said}: pointed at, and it does not show: ${rest.fill} then ${over.fill}`);
            if (!down.down) wrong.push(`${said}: was not held`);
            if (off(rest.fill, down.fill) < 6) wrong.push(`${said}: held, and it does not show: ${rest.fill} then ${down.fill}`);
            for (const s of [over, down]) if (off(s.fill, tool) < 120) wrong.push(`${said}: its words are lost on its fill: ${tool} on ${s.fill}`);
          }
          // A primary, pointed at, then the keys on it as well.
          if (opened && !d.touch && POINTED[view]) {
            const sel = POINTED[view], mouse = (x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" }), settle = () => app.run("new Promise((r) => setTimeout(() => r(true), 250))");
            await app.run("(document.activeElement?.blur?.(), true)");
            await mouse(1, 1);
            await settle();
            const rest = await app.run(FILL(sel));
            await mouse(rest.x, rest.y);
            await settle();
            const over = await app.run(FILL(sel));
            if (SHOTS) await closeUp(`${view}-pointed-primary`, mode, sel);
            for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
            await app.run(`(${shown(sel)}.focus({ preventScroll: true, focusVisible: true }), true)`);
            await settle();
            const both = await app.run(FILL(sel));
            await app.run("(document.activeElement?.blur?.(), true)");
            await mouse(1, 1);
            await settle();
            pointed++;
            t.diagnostic(`${view}, ${mode}: a primary's words ${contrast(over.ink, over.fill).toFixed(2)}:1 pointed at, ${contrast(both.ink, both.fill).toFixed(2)}:1 with the keys on it too`);
            if (!over.on || !both.on || !both.keys) wrong.push(`${view}, ${mode}: the primary was not pointed at, or never took the keys: ${J({ over, both })}`);
            for (const [how, now] of [["pointed at", over], ["pointed at with the keys on it", both]]) {
              if (Math.max(...now.fill.map((v, i) => Math.abs(v - rest.fill[i]))) < 8) wrong.push(`${view}, ${mode}: a primary ${how} does not show it: ${rest.fill} then ${now.fill}`);
              if (contrast(now.ink, now.fill) < 7) wrong.push(`${view}, ${mode}: a primary's words are lost ${how}: ${now.ink} on ${now.fill}`);
            }
          }
          if (opened && view === "xlsx-filter") for (let n = 0, at; (at = await app.run(QUIET(n))); n++) {
            // A finger's press is held by the mouse's button (`:active` is the same); a row has none to show under a finger.
            if (d.touch && at.row) continue;
            const mouse = (type, x, y) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
            await mouse("mouseMoved", at.x, at.y);
            if (d.touch) await mouse("mousePressed", at.x, at.y);
            await app.run("new Promise((r) => setTimeout(() => r(true), 250))");
            const now = await app.run(QUIET(n)), said = `${view}, ${mode}: ${at.name}`;
            await mouse("mouseMoved", 1, 1);
            if (d.touch) await mouse("mouseReleased", 1, 1);
            quiet++;
            if (!(d.touch ? now.down : now.on)) wrong.push(`${said}: was not ${d.touch ? "pressed" : "pointed at"}`);
            if (Math.max(...now.fill.map((v, i) => Math.abs(v - at.fill[i]))) < 6) wrong.push(`${said}: ${d.touch ? "pressed" : "pointed at"}, and it does not show: ${at.fill} then ${now.fill}`);
            if (now.off < 3.5) wrong.push(`${said}: its fill stands ${now.off.toFixed(1)} from the popover's edge`);
            if (d.touch && at.bulk && (now.tall < 43.5 || Math.abs(now.face - 32) > 0.5)) wrong.push(`${said}: a ${now.face}px face in a ${now.tall}px target`);
          }
          if (opened && WALKED[view]) {
            await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
            await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
            const k = { bad: [], seen: 0, held: [] };
            // (A phone upright with files to step through has the way back in `Rev N ▾` alone.)
            for (const what of [d.id === "phone" && view === "xlsx-rev-1" ? `${MAIN} .dlv-bar .dlv-rev-btn` : WALKED[view]].flat()) {
              const one = await app.run(KEYED(what));
              if (!one.seen) wrong.push(`${view}, ${mode}: the keys reached none of ${what}`);
              k.bad.push(...one.bad), (k.seen += one.seen), k.held.push(...one.held);
            }
            keyed += k.seen;
            const phoneFind = d.id === "phone" && view.endsWith("-find");
            if (SHOTS) for (const [what, sel] of Object.entries(CLOSE[view] ?? {})) await closeUp(`${view}-keys-${what}`, mode, sel, true);
            if (HELD[view] && !phoneFind && !k.held.some((n) => HELD[view].test(n))) wrong.push(`${view}, ${mode}: the keys were never on ${HELD[view]}: ${J(k.held)}`);
            if (view === "xlsx-find" && !phoneFind) {
              // Find opens on All sheets. The arrows move the choice with the keys: This sheet, chosen by them, is held to the same.
              const scope = (t) => named(".dlv-ss-find-scope [role=radio]", t);
              await app.run(`(${scope("All sheets")}).focus({ focusVisible: true }), true`);
              for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
              await app.until(`(${scope("This sheet")}).getAttribute("aria-checked") === "true" && document.activeElement === (${scope("This sheet")})`, 5_000).catch(() => wrong.push(`${view}, ${mode}: the left arrow did not choose This sheet`));
              const next = await app.run(KEYED(WALKED[view]));
              keyed += next.seen;
              if (!next.held.includes("This sheet")) wrong.push(`${view}, ${mode}: the keys were never on This sheet, chosen: ${J(next.held)}`);
              k.bad.push(...next.bad);
            }
            if (view === "xlsx-filter" && k.seen < 6) wrong.push(`${view}, ${mode}: the keys reached ${k.seen} of the filter's controls`);
            for (const b of k.bad) wrong.push(`${view}, ${mode}: ${b}`);
          }
        }
      }
      t.diagnostic(`${d.id}: ${VIEWS.length} views in two modes; ${J(seen)}; ${keyed} tools walked by the keys; ${quiet} of the filter's pointed at or pressed${d.rtl ? `; ${tracks} tracks and ${counts} counts right to left` : ""}${plates ? `; ${plates} plates` : ""}`);
      const least = d.least ?? (d.only ? 4 : 10), filter = VIEWS.some(([view]) => view === "xlsx-filter");
      assert.ok(seen.fields > least && seen.painted > least && seen.on > least * 2, `the controls were read: ${J(seen)}`);
      assert.ok(keyed > least, `the keys were walked over the tools: ${keyed}`);
      if (d.rtl) assert.ok(tracks >= 2, `a track was seated right to left, in Dark and in Light: ${tracks}`);
      if (d.rtl && VIEWS.some(([view]) => view === "pptx-find")) assert.ok(counts >= 4, `Docs' and Slides' counts were read right to left: ${counts}`);
      if (d.id === "tablet") assert.ok(plates >= 40, `the Finds' and the notes' plates were read: ${plates}`);
      if (d.id === "desktop") assert.equal(pointed, 4, `Accept and Use signature were pointed at, in Dark and in Light: ${pointed}`);
      if (filter) assert.ok(quiet >= 4, `the filter's own were pointed at or pressed: ${quiet}`);
      assert.deepEqual(wrong, []);
    } finally {
      await app.close();
    }
  });
}

test("a phone's bar held upright, 390px and 360px, left to right and right to left: nothing in it over anything else, and the name read", { skip, timeout: 900_000 }, async (t) => {
  const { READY, openShowcase } = await import("./deliverables-short-wide-probe.mjs");
  const { cmd, hubRead, registerKept, uploadKept } = await import("./deliverables-seed.mjs");
  const { createHash } = await import("node:crypto");
  const s = await openShowcase({ signal: t.signal });
  const PHONES = [390, 360].map((width) => ({ name: `${width}px`, width, height: width === 390 ? 844 : 800, touch: true, mobile: true }));
  /** `check` with the page left to right, then right to left. */
  const ways = async (check) => {
    try {
      for (const dir of ["ltr", "rtl"]) {
        await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await s.drawn();
        await check(dir);
      }
    } finally {
      await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
    }
  };
  /** What the bar measures, held to what is so of it in every state: `least` letters of the name at the least. */
  const read = async (what, dir, least = 1) => {
    const m = { ...(await s.app.run(BARE)), ...(({ letters, of }) => ({ letters, of }))(await s.app.run(NAMED)) }, at = (words) => `${what}, ${dir}: ${words} (${J(m)})`;
    t.diagnostic(`${what}, ${dir}: name ${m.name}px, ${m.letters} of ${m.of} letters; faces ${m.faces}px apart at the least; ${m.parts.map(([is, l, r]) => `${is} ${l}-${r}`).join(" · ")}`);
    assert.equal(m.rtl, dir === "rtl", at("the bar reads that way"));
    assert.deepEqual([m.over, m.out, m.small], [[], [], []], at("nothing over anything else or past the bar, every button a finger's"));
    // Close and the steps, edge to edge as a strip's: the group stands 4px before the name, each a finger's target.
    assert.ok(m.trail >= 3.9 && m.up >= 43.9, at("the group clear of the name, a finger's targets"));
    assert.ok(m.overflowX <= 1, at("nothing sideways"));
    assert.ok(Math.abs(m.end - 8) <= 0.6, at("More's target ends 8px from the edge, its face 14px"));
    assert.ok(m.name > 0 && m.letters >= least, at(`the name read, ${least} letters at the least`));
    // The group is one width in every state: the name starts 4px after it, whatever comes and goes.
    assert.ok(Math.abs(m.start - 140) <= 0.6, at("the name starts 140px in, as at rest"));
    return { m, at };
  };
  /** The word read out and not drawn while the line under the bar says it; drawn, clear of the rest, where there is no such line. */
  const once = async ({ m, at }, word, acts, bare = true) => {
    assert.deepEqual(m.save, { said: word, drawn: false, live: "status polite" }, at("the word read out alone"));
    const { under, tall, ...line } = m.line;
    assert.deepEqual(line, { shown: true, acts, pills: true, row: true, apart: acts.length > 1 ? 8 : null, faces: acts.map(() => 32), targets: true, inside: true }, at("the line under the bar says it, its ways out 32px pills in 44px targets, on one row, 8px apart"));
    assert.ok(under >= 11.4 && under <= 13.1, at("12px under their faces"));
    if (!bare) return;
    assert.equal(await s.app.run(MARK(false)), 1, at("one line marked"));
    const b = await s.app.run(BARE);
    assert.equal(await s.app.run(MARK(true)), 1, at("marked again"));
    assert.deepEqual([b.save.said, b.save.drawn], [word, true], at(`with no such line the word is drawn: ${J(b)}`));
  };
  /** The failed save sent again and answered as a conflict. */
  const conflict = async () => {
    await s.app.run("(window.__conflict = true, true)");
    await s.press(`document.querySelector(${J(`${MAIN} .dlv-save-notice .dlv-retry`)})`);
    await s.app.until(`!!document.querySelector(${J(`${MAIN} .dlv-save.is-conflict`)}) && !![...document.querySelectorAll(${J(`${MAIN} .dlv-save-notice button`)})].some((b) => b.textContent.trim() === "Discard edits")`, 20_000);
    await s.app.run("(document.activeElement?.blur?.(), true)");
    await s.drawn();
  };
  /**
   * A PDF whose save failed taken on to a conflict, an area of its page redacted and not applied. A redaction is never saved
   * by itself, so a copy of the file has to be written with it: the one download that asks the editor again, and can fail.
   */
  const redactedConflict = async () => {
    await s.app.run(`(document.querySelector(${J(`${MAIN} .pdfe-groups [aria-label="Tools"] [aria-label="Redact"]`)}).click(), true)`);
    await s.app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-overlay[data-tool="redact"][data-drawing]`)})`, 5_000);
    const b = await s.app.run(`(() => { const b = document.querySelector(${J(`${MAIN} .pdfe-overlay`)}).getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height }; })()`), at = (f) => ({ x: Math.round(b.x + b.w * f), y: Math.round(b.y + b.h * f), id: 1 });
    for (const [type, points] of [["touchStart", [at(0.3)]], ["touchMove", [at(0.45)]], ["touchMove", [at(0.6)]], ["touchEnd", []]]) await s.app.send("Input.dispatchTouchEvent", { type, touchPoints: points });
    await s.app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-live .pdfe-redact:not([data-draft])`)})`, 10_000);
    // The next edit is saved, and meets the conflict.
    const turn = `[...document.querySelectorAll(${J(`${MAIN} button`)})].find((b) => b.getAttribute("aria-label") === "Turn page right" && !b.disabled)`;
    await s.app.run("(window.__conflict = true, true)");
    await s.app.until(`!!(${turn})`, 10_000);
    await s.app.run(`(${turn}.click(), true)`);
    await s.app.until(`!!document.querySelector(${J(`${MAIN} .dlv-save.is-conflict`)}) && [...document.querySelectorAll(${J(`${MAIN} .dlv-save-notice button`)})].some((b) => b.textContent.trim() === "Discard edits")`, 20_000);
    await s.app.run("(document.activeElement?.blur?.(), true)");
    await s.drawn();
  };
  const PILL = `document.querySelector(${J(`${MAIN} .dlv-bar .dlv-proposal-pill`)})`, SAVE = `document.querySelector(${J(`${MAIN} .dlv-bar .dlv-save`)})`;
  try {
    for (const d of PHONES) {
      for (const one of [false, true]) {
        await t.test(`${d.name}: a workbook's save that failed, then met a conflict, ${one ? "one revision and no proposal" : "a proposal waiting"}`, async () => {
          await s.device(d);
          await s.app.run(CONFLICTS);
          await s.saveFailed({ one });
          await ways(async (dir) => {
            const r = await read(`${d.name}, Save failed, ${one ? "no proposal" : "a proposal"}`, dir, 3);
            assert.equal(r.m.history, 2, r.at("Undo and Redo in the bar"));
            assert.ok(r.m.faces >= 5.9, r.at("6px between any two faces at the least"));
            const way = dir === "rtl" ? -1 : 1;
            assert.deepEqual(await s.app.run(POINTS(`${MAIN} .dlv-bar`)), [["undo", way], ["redo", way]], r.at("Undo and Redo point the way the page reads"));
            for (const to of [0, 1]) {
              await s.app.run(`((e) => { e.scrollLeft = (getComputedStyle(e).direction === "rtl" ? -1 : 1) * ${to} * e.scrollWidth; return true; })(document.querySelector(${J(`${MAIN} .dlv-sheet-foot .dlv-tabs`)}))`);
              await s.drawn();
              const m = await s.app.run(TABS), held = (what) => `${d.name}, the sheet's tabs while editing, ${dir}, scrolled to ${to ? "the end" : "the start"}: ${what} (${J(m)})`;
              t.diagnostic(held("read"));
              for (const x of m.tabs) assert.ok(Math.min(...x.room) >= 9.4, held(`10px either side of ${x.name}`));
              assert.deepEqual(m.adds, [true, true], held("Add sheet and More whole at the row's end"));
              assert.ok(to ? m.tabs.at(-1).whole : m.tabs.find((x) => x.on).whole, held(to ? "the last tab whole" : "the one in view whole"));
            }
            await s.app.run(`((e) => { e.scrollLeft = 0; return true; })(document.querySelector(${J(`${MAIN} .dlv-sheet-foot .dlv-tabs`)}))`);
            if (one) assert.equal(r.m.rev, "Rev 1", r.at("a plain chip"));
            else assert.deepEqual([r.m.pill, r.m.listed, /, 1 proposal waiting$/.test(r.m.rev)], [false, true, true], r.at("the pill folded into Version history, which says so"));
            await once(r, "Save failed", ["Retry"]);
          });
          // A signed file (its badge stood in for): two lines, the plain `Rev 1` on the gutter as Close's glyph over it, Undo and Redo or not.
          if (one) {
            const lines = await s.app.run(`(() => { const rev = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev`)}), b = rev.parentElement.insertBefore(Object.assign(document.createElement("button"), { type: "button", className: "dlv-sig-btn", textContent: "Signed" }), rev.nextSibling), l = (e) => e.getBoundingClientRect().left; const m = { trail: l(document.querySelector(${J(`${MAIN} .dlv-bar .dlv-close .ic`)})), rev: l(rev), history: document.querySelectorAll(${J(`${MAIN} .dlv-nav-tools .dlv-tool-group button`)}).length }; b.remove(); return m; })()`);
            assert.ok(lines.history === 2 && Math.abs(lines.trail - lines.rev) <= 1.6, `${d.name}, a signed file: Rev 1 starts where Close does: ${J(lines)}`);
            // Its name, too, starts in one place, Undo and Redo there or not.
            const starts = await s.app.run(`(() => { const name = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-title`)}), rev = document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev`)}), b = rev.parentElement.insertBefore(Object.assign(document.createElement("button"), { type: "button", className: "dlv-sig-btn", textContent: "Signed" }), rev.nextSibling), g = document.querySelector(${J(`${MAIN} .dlv-nav-tools .dlv-tool-group`)}), was = g.nextSibling, home = g.parentNode, l = () => name.getBoundingClientRect().left; const edited = l(); g.remove(); const rest = l(); home.insertBefore(g, was); b.remove(); return { edited, rest }; })()`);
            assert.ok(Math.abs(starts.edited - starts.rest) <= 0.6, `${d.name}, a signed file: the name never moves: ${J(starts)}`);
          }
          // An upload: how far it has come is drawn, the pill and Undo and Redo put away while it runs.
          await s.app.run(`((e) => { window.__save = [e.className, e.textContent]; e.className = "dlv-save is-saving is-uploading"; e.textContent = "Uploading 100%"; return true; })(${SAVE})`);
          await ways(async (dir) => {
            const { m, at } = await read(`${d.name}, an upload, ${one ? "no proposal" : "a proposal"}`, dir);
            assert.deepEqual([m.save.said, m.save.drawn, m.history, m.pill], ["Uploading 100%", true, 0, false], at("the upload drawn, the rest put away"));
          });
          await s.app.run(`((e) => { [e.className, e.textContent] = window.__save; return true; })(${SAVE})`);
          await conflict();
          await ways(async (dir) => {
            const r = await read(`${d.name}, Conflict, ${one ? "no proposal" : "a proposal"}`, dir, 3);
            assert.equal(r.m.history, 0, r.at("no Undo or Redo in a conflict"));
            assert.equal(r.m.pill, false, r.at("a proposal is in Version history"));
            await once(r, "Conflict", ["Download my version", "Discard edits"]);
          });
          await s.letGo(d);
          // The same file at rest, before a first edit: `read` holds its name to the one start.
          await s.open("sheet");
          await ways(async (dir) => {
            const r = await read(`${d.name}, at rest, ${one ? "no proposal" : "a proposal"}`, dir);
            assert.deepEqual([r.m.history, r.m.pill], [0, false], r.at("no Undo or Redo yet"));
          });
        });
      }
      await t.test(`${d.name}: Markdown's and a PDF's save that failed, then met a conflict`, async () => {
        for (const kind of ["md", "pdf"]) {
          await s.device(d);
          await s.app.run(CONFLICTS);
          await s.saveFailed({ kind });
          await ways(async (dir) => {
            await once(await read(`${d.name}, ${kind}, Save failed`, dir), "Save failed", ["Retry"]);
            const marks = await s.app.run(POINTS(MAIN)), way = dir === "rtl" ? -1 : 1;
            assert.deepEqual(marks, [["undo", way], ["redo", way]], `${d.name}, ${kind}, ${dir}: its tools' Undo and Redo point the way the page reads`);
          });
          if (kind === "pdf") await redactedConflict();
          else await conflict();
          await ways(async (dir) => once(await read(`${d.name}, ${kind}, Conflict`, dir), "Conflict", ["Download my version", "Discard edits"]));
          // A PDF whose copy cannot be made: the line says so, and still that there is a newer version (the bar draws no word).
          if (kind === "pdf") {
            await s.app.run(STOPS);
            await s.app.run("(window.__stops = true, true)");
            await s.app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-save-notice button`)})].find((b) => b.textContent.trim() === "Download my version").click(), true)`);
            await s.app.until(`/couldn't be downloaded/.test(document.querySelector(${J(`${MAIN} .dlv-save-notice`)})?.textContent ?? "")`, 20_000);
            assert.equal(await s.app.run(`document.querySelector(${J(`${MAIN} .dlv-save-notice > span`)}).textContent`), "There's a newer version of this PDF, and yours couldn't be downloaded. The PDF editor stopped. Try that again.");
            await ways(async (dir) => once(await read(`${d.name}, pdf, Conflict, no download`, dir), "Conflict", ["Download my version", "Discard edits"], false));
            await s.app.run("(window.__stops = false, true)");
          }
          await s.letGo(d);
        }
      });
      await t.test(`${d.name}: an older revision with a proposal waiting`, async () => {
        await s.device(d);
        await s.open("xlsx");
        await pickRevision(s.app, "Rev 1");
        await s.app.until(`!!document.querySelector(${J(`${MAIN} .dlv-bar .dlv-head-btn`)})`, 10_000);
        await ways(async (dir) => {
          const { m, at } = await read(`${d.name}, Rev 1`, dir, d.width === 390 ? 6 : 4);
          assert.deepEqual([m.pill, m.listed], [false, true], at("the pill folded into Version history"));
          assert.match(m.rev, /^Version history, Viewing rev 1\b.*, 1 proposal waiting$/, at("which says so"));
        });
        // One that Version history does not list keeps its pill: nothing else says it waits.
        await s.app.run(`(${PILL}.removeAttribute("data-listed"), true)`);
        const { m, at } = await read(`${d.name}, Rev 1, a proposal not listed`, "ltr", 0);
        assert.equal(m.pill, true, at("the pill drawn"));
        await s.app.run(`(${PILL}.setAttribute("data-listed", ""), true)`);
      });
      await t.test(`${d.name}: a PDF at rest with a proposal waiting: Edit in the bar, the proposal in Version history`, async () => {
        if (!s.w.files.pdfProposed) {
          const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
          const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === "pdf"), name = "Launch plan.pdf", bytes = Buffer.from(revisions[0].bytes);
          const deliverable = registerKept(s.app.hub, { project: s.w.project, thread: s.w.thread, name, mime, bytes });
          const next = Buffer.concat([bytes, Buffer.from("\n% proposed\n")]);
          cmd(s.app.hub, "deliverable.commit_revision", { deliverable, state: "proposed", content_ref: { kind: "attachment", attachment: uploadKept(s.app.hub, name, mime, next) }, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: "The plan, proposed", expect_head: hubRead(s.app.hub, "deliverables.get", { deliverable }).head.id }, s.w.thread);
          s.w.files.pdfProposed = { deliverable, name };
        }
        await s.device(d);
        await s.open("pdf", "pdfProposed");
        await s.app.until(`!!${PILL} && !!document.querySelector(${J(`${MAIN} .dlv-bar .pdfe-toggle`)})`, 20_000);
        await ways(async (dir) => {
          const { m, at } = await read(`${d.name}, a PDF at rest`, dir);
          assert.deepEqual([m.pill, m.listed, m.edit, m.history], [false, true, true, 0], at("Edit, no Undo or Redo, and the proposal in Version history"));
          // (At 360px that row, a page's steps and its zoom, is as wide as the screen: Search stands 4px from its edge.)
          if (d.width !== 390) return;
          const ends = await s.app.run(`(() => { const end = (all) => { const b = [...all].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect()); return ${J(dir)} === "rtl" ? Math.min(...b.map((x) => x.left)) : Math.max(...b.map((x) => x.right)); }; return { more: end(document.querySelectorAll(${J(`${MAIN} > .dlv-bar button`)})), search: end(document.querySelectorAll(${J(`${MAIN} .dla-tools button`)})) }; })()`);
          assert.ok(Math.abs(ends.more - ends.search) <= 0.6, at(`More ends where Search under it does: ${J(ends)}`));
        });
      });
      await t.test(`${d.name}: Find's row runs edge to edge under the bar, and an Office file's Find is centred in it`, async () => {
        await s.device(d);
        for (const kind of ["md", "docx"]) {
          await s.open(kind);
          await s.find();
          await ways(async (dir) => {
            const m = await s.app.run(`(() => { const bar = document.querySelector(${J(`${MAIN} > .dlv-bar`)}), e = bar.querySelector(":scope > .dlv-find-row, :scope > .dlv-bar-find:not(:empty)"), r = e.getBoundingClientRect(), b = bar.getBoundingClientRect(); return { is: e.className, l: r.left - b.left, r: b.right - r.right, overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, bar.scrollWidth - bar.clientWidth) }; })()`);
            const each = kind === "md" ? 0 : 4;
            assert.ok(Math.abs(m.l - each) <= 0.6 && Math.abs(m.r - each) <= 0.6 && m.overflowX <= 1, `${d.name}, ${kind}, ${dir}: ${each}px at either end: ${J(m)}`);
          });
          await s.closeFind();
        }
      });
    }
    // Where the line scrolls away with the file, the bar goes on saying it (Review 1 P2-1).
    const SIDE = { name: "640×360", width: 640, height: 360, touch: true, mobile: true };
    for (const [d, kind] of [[PHONES[0], "md"], [SIDE, "md"], [SIDE, "pdf"]]) {
      await t.test(`${d.name}: ${kind === "md" ? "Markdown's Preview" : "a PDF"}, scrolled: Save failed, then Conflict, still in the bar`, async () => {
        await s.device(d);
        await s.app.run(CONFLICTS);
        await s.saveFailed({ kind });
        const preview = async () => {
          if (kind !== "md") return;
          const button = `[...document.querySelectorAll(${J(`${MAIN} button`)})].find((b) => (b.getAttribute("aria-label") ?? b.textContent.trim()) === "Preview" && b.getClientRects().length)`;
          await s.app.until(`!!(${button})`, 10_000);
          await s.app.run(`(${button}.click(), true)`);
          await s.app.until(`!!document.querySelector(${J(`${MAIN} .dla-md:not([data-editing]) .dla-md-body`)})`, 10_000);
        };
        const check = async (word) => ways(async (dir) => {
          const m = await s.app.run(SCROLLED), at = (what) => `${d.name}, ${kind}, ${word}, scrolled, ${dir}: ${what} (${J(m)})`;
          t.diagnostic(at("read"));
          // (A PDF's conflict there is one short row: some of its words may still be in sight. The bar says it all the same.)
          assert.ok(m.moved.length > 0 && (m.words.length === 0 || (kind === "pdf" && word === "Conflict")), at("the line's words are out of sight"));
          assert.deepEqual(m.save, { said: word, drawn: true, whole: true }, at("the bar says it"));
          assert.ok(m.over.length === 0 && m.clear && m.name > 0 && m.overflowX <= 1, at("clear of the rest, the name read"));
        });
        await preview();
        await check("Save failed");
        await s.app.run(`(document.querySelector(${J(`${MAIN} .dlv-save-notice`)}).scrollIntoView({ block: "center" }), true)`);
        await conflict();
        await check("Conflict");
        await s.letGo(d);
      });
    }
    // A table's rows keep a height of their own, so its line goes where the window is short: a phone on its side, or upright
    // with its keyboard up. On a phone the bar always says it (Review 2 Minor), clear of the rest with a proposal waiting too.
    const TABLES = [[SIDE, true], [{ name: "360×380", width: 360, height: 380, touch: true, mobile: true }, true], [{ name: "360×640", width: 360, height: 640, touch: true, mobile: true }, false], [{ name: "390×844", width: 390, height: 844, touch: true, mobile: true }, false], [{ name: "448×998", width: 448, height: 998, touch: true, mobile: true }, false]];
    for (const proposed of [false, true]) for (const [d, goes] of TABLES) {
      await t.test(`${d.name}: a table (CSV), scrolled${proposed ? ", a proposal waiting" : ""}: Conflict still in the bar`, async () => {
        READY.csv ??= ".dla-grid-c";
        if (proposed && !s.w.files.csvProposed) {
          const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
          const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === "csv"), name = "Regional orders, the second draft.csv", bytes = Buffer.from(revisions[0].bytes);
          const deliverable = registerKept(s.app.hub, { project: s.w.project, thread: s.w.thread, name, mime, bytes });
          const next = Buffer.concat([bytes, Buffer.from("\n")]);
          cmd(s.app.hub, "deliverable.commit_revision", { deliverable, state: "proposed", content_ref: { kind: "attachment", attachment: uploadKept(s.app.hub, name, mime, next) }, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: "The orders, proposed", expect_head: hubRead(s.app.hub, "deliverables.get", { deliverable }).head.id }, s.w.thread);
          s.w.files.csvProposed = { deliverable, name };
        }
        await s.device(d);
        await s.app.run(CONFLICTS);
        await s.app.run("(window.__conflict = true, true)");
        await s.open("csv", proposed ? "csvProposed" : "csv");
        const named = (n) => `[...document.querySelectorAll(${J(`${MAIN} button`)})].find((b) => (b.getAttribute("aria-label") ?? b.textContent.trim()) === ${J(n)} && !b.disabled)`;
        await s.app.run(`(${named("Edit")}?.click(), true)`);
        await s.app.until(`!!(${named("Add row")})`, 10_000);
        await s.app.run(`(${named("Add row")}.click(), true)`);
        await s.app.until(`!!document.querySelector(${J(`${MAIN} .dlv-save.is-conflict`)}) && !!document.querySelector(${J(`${MAIN} .dlv-save-notice`)})`, 20_000);
        await s.app.run("(document.activeElement?.blur?.(), true)");
        await s.drawn();
        for (const word of ["Conflict", "Save failed"]) {
          // (The longer word in its place: the bar at its fullest.)
          if (word === "Save failed") await s.app.run(`((e) => { e.className = "dlv-save is-error"; e.textContent = "Save failed"; return true; })(${SAVE})`);
          await ways(async (dir) => {
            const m = await s.app.run(SCROLLED), b = { ...(await s.app.run(BARE)), letters: (await s.app.run(NAMED)).letters }, at = (what) => `${d.name}, csv, ${word}, ${proposed ? "a proposal, " : ""}scrolled, ${dir}: ${what} (${J(m)} ${J(b)})`;
            t.diagnostic(at("read"));
            if (goes) assert.ok(m.moved.length > 0 && m.words.length === 0, at("the line's words are out of sight"));
            assert.deepEqual(m.save, { said: word, drawn: true, whole: true }, at("the bar says it"));
            assert.ok(m.over.length === 0 && m.clear && m.name > 0 && m.overflowX <= 1, at("clear of the rest, the name read"));
            assert.deepEqual([b.over, b.out, b.small], [[], [], []], at("nothing over anything else or past the bar"));
            if (d === SIDE) return;
            const [least, start] = [8, 140];
            assert.ok(b.letters >= least && Math.abs(b.start - start) <= 0.6, at(`${least} letters of the name at the least, from where it starts at rest`));
            assert.equal(b.pill, false, at("a proposal is in Version history, which says one waits"));
            if (proposed) assert.match(b.rev, /, 1 proposal waiting$/, at("its button says so"));
          });
        }
        await s.letGo(d);
      });
    }
    // The sheet in view's tab is brought in whole, clear of Add sheet and More, whatever put it in view; a row a person
    // scrolled away stays there through an edit and its save (Review 1 P2-1).
    for (const [width, height] of [[360, 640], [390, 844]]) for (const dir of ["ltr", "rtl"]) {
      await t.test(`${width}px, ${dir}: the row of sheet tabs follows the sheet in view, and nothing else`, async () => {
        const d = { name: `${width}×${height}`, width, height, touch: true, mobile: true }, ROW = `document.querySelector(${J(`${MAIN} .dlv-sheet-foot .dlv-tabs`)})`;
        const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
        const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === "xlsx");
        const deliverable = registerKept(s.app.hub, { project: s.w.project, thread: s.w.thread, name: `Tabs ${width} ${dir}.xlsx`, mime, bytes: Buffer.from(revisions[0].bytes) });
        s.w.files.tabs = { deliverable };
        const head = () => hubRead(s.app.hub, "deliverables.get", { deliverable }).head;
        /** (By its bytes: edits one after another are one revision.) The save of what `act` does landed, and drawn. */
        const landed = async (act) => {
          const was = head().sha256;
          assert.match(was ?? "", /^[0-9a-f]{64}$/);
          await act();
          for (let n = 0; head().sha256 === was; n++) {
            assert.ok(n < 60, `${d.name}, ${dir}: the edit was never saved`);
            await new Promise((r) => setTimeout(r, 400));
          }
          await new Promise((r) => setTimeout(r, 1500));
          await s.drawn();
        };
        const read = async (what) => {
          await s.drawn();
          const m = await s.app.run(TABS), at = (words) => `${d.name}, ${dir}, ${what}: ${words} (${J(m)})`;
          t.diagnostic(at("read"));
          assert.deepEqual(m.page, [0, 0], at("the page never moves"));
          assert.deepEqual([m.scrolled, m.more], [m.at > 1, m.run - m.at > 1], at("its ends marked as they are"));
          return { m, at };
        };
        /** The one tab in view is `name`'s, whole; Add sheet and More (`adds` of them) too. */
        const whole = async (what, name, adds = 2) => {
          const { m, at } = await read(what), on = m.tabs.filter((x) => x.on);
          assert.deepEqual(on.map((x) => [x.name, x.whole]), [[name, true]], at("the sheet in view's tab, whole"));
          assert.deepEqual(m.adds, Array(adds).fill(true), at("Add sheet and More, whole"));
          return { m, at };
        };
        const onTab = (name) => `${ROW}?.querySelector('[role="tab"][aria-selected="true"]')?.textContent.trim() === ${J(name)}`;
        const pick = async (n, name) => {
          await s.press(`${ROW}.querySelectorAll('[role="tab"]')[${n}]`);
          await s.app.until(onTab(name), 10_000);
        };
        const add = async (name) => {
          await s.app.until(`!!${ROW}.querySelector('[aria-label="Add sheet"]:not(:disabled)')`, 10_000);
          await s.press(`${ROW}.querySelector('[aria-label="Add sheet"]')`);
          await s.app.until(onTab(name), 10_000);
        };
        const toStart = () => s.app.run(`(${ROW}.scrollLeft = 0, true)`);
        await s.device(d);
        await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        try {
          await s.open("xlsx", "tabs");
          await pick(2, "Assumptions");
          const third = await whole("the third sheet picked", "Assumptions");
          if (third.m.at > 1) assert.equal(third.m.fades[0], "24px", third.at("a fade where the row was scrolled from"));
          await toStart();
          await pick(0, "Budget");
          await s.find("Contingency");
          await s.app.until(onTab("Assumptions"), 10_000);
          await s.closeFind();
          await whole("a match found on the third sheet", "Assumptions");
          await landed(() => add("Sheet4"));
          await whole("a sheet added", "Sheet4");
          await landed(() => add("Sheet5"));
          await whole("another added", "Sheet5");
          // Scrolled away, then a cell typed in: applied, saved and drawn again, and the row still where it was left.
          await toStart();
          const cell = `document.querySelector(${J(`${MAIN} .dlv-formula input`)})`;
          await landed(async () => {
            await s.press(`document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="1:1"]`)})`);
            await s.app.until(`!!${cell} && !${cell}.disabled && !${cell}.readOnly`, 8_000);
            await s.app.run(`(${cell}.focus(), ${cell}.select(), true)`);
            await s.app.send("Input.insertText", { text: "4321" });
            await s.key("Enter", "Enter", 13);
            await new Promise((r) => setTimeout(r, 500));
            const typed = await read("a cell typed in");
            assert.equal(typed.m.at, 0, typed.at("the row where it was left"));
          });
          const kept = await read("the cell saved");
          assert.equal(kept.m.at, 0, kept.at("the row still where it was left"));
          assert.deepEqual(kept.m.tabs.filter((x) => x.on).map((x) => [x.name, x.whole]), [["Sheet5", false]], kept.at("away from the sheet in view, as the person left it"));
          await landed(async () => {
            await s.app.until(`!!${ROW}.querySelector('[aria-label="Add sheet"]:not(:disabled)')`, 10_000);
            await s.app.run(`(${ROW}.querySelector('[role="tab"][aria-selected="true"]').dispatchEvent(new MouseEvent("dblclick", { bubbles: true })), true)`);
            await s.app.until(`document.activeElement?.matches(".dlv-tab-input")`, 5_000);
            await s.app.run("(document.activeElement.select(), true)");
            await s.app.send("Input.insertText", { text: "Risks by region" });
            await s.key("Enter", "Enter", 13);
            await s.app.until(onTab("Risks by region"), 10_000);
          });
          await whole("the sheet in view renamed", "Risks by region");
          // Those five in an older revision, another committed over it, are view only: no Add sheet or More, so the row's own
          // end says it goes on.
          const five = head().id, next = Buffer.from(revisions[1].bytes);
          cmd(s.app.hub, "deliverable.commit_revision", { deliverable, state: "committed", content_ref: { kind: "attachment", attachment: uploadKept(s.app.hub, `Tabs ${width} ${dir}.xlsx`, mime, next) }, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: "The budget, again", expect_head: five }, s.w.thread);
          await s.open("xlsx", "tabs");
          await s.app.run(`(__pill.go({ project: ${J(s.w.project)}, screen: { kind: "deliverable", id: ${J(deliverable)}, rev: ${J(five)} } }), true)`);
          await s.app.until(`!!${ROW} && !${ROW}.querySelector(".dlv-tab-add") && ${ROW}.querySelectorAll('[role="tab"]').length === 5`, 20_000);
          await new Promise((r) => setTimeout(r, 1200));
          await toStart();
          const view = await read("view only");
          assert.ok(view.m.run > 1 && view.m.more && view.m.adds.length === 0, view.at("more past its end"));
          assert.deepEqual(view.m.fades, ["0px", "32px"], view.at("a fade at that end alone"));
          assert.match(view.m.mask, /linear-gradient/, view.at("drawn"));
          await s.app.run(`(${ROW}.querySelectorAll('[role="tab"]')[4].click(), true)`);
          await s.app.until(onTab("Risks by region"), 10_000);
          const last = await whole("view only, the last sheet picked", "Risks by region", 0);
          assert.deepEqual(last.m.fades, ["24px", "0px"], last.at("a fade where it was scrolled from alone"));
        } finally {
          await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
          await s.letGo(d);
        }
      });
    }
    // A workbook's conflict on a phone on its side is one row, as its failed save is, so the sheet keeps its rows (R6).
    for (const [width, height] of [[640, 360], [667, 375], [844, 390]]) {
      await t.test(`${width}×${height}: a workbook's conflict is one row, its words and pills clear of each other`, async () => {
        const d = { name: `${width}×${height}`, width, height, touch: true, mobile: true };
        await s.device(d);
        await s.app.run(CONFLICTS);
        await s.saveFailed();
        await conflict();
        await ways(async (dir) => {
          const m = await s.app.run(SIDELINE), at = (what) => `${d.name}, Conflict, ${dir}: ${what} (${J(m)})`;
          t.diagnostic(at("read"));
          assert.equal(m.rtl, dir === "rtl", at("the line reads that way"));
          assert.ok(m.h <= 45.6 && m.lines <= 2 && m.inside, at("one 44px row and its rule, all of it inside"));
          assert.ok(m.clear >= 11.4 && Math.abs(m.apart - 8) <= 0.6 && Math.abs(m.end - 14) <= 0.6, at("12px from the words, 8px apart, 14px from the edge"));
          assert.deepEqual([m.faces, m.targets.every((x) => x >= 43.9)], [[32, 32], true], at("32px faces in 44px targets"));
          assert.ok(m.rows >= 3 && m.overflowX <= 1, at("three rows of the sheet whole, nothing sideways"));
        });
        await s.letGo(d);
      });
    }
    // A larger phone, over the 440px Undo and Redo fold the pill at: an upload's words put all three away there too (Review 2 P2).
    await t.test("448px: an upload running, with Undo, Redo and a proposal in the bar: nothing over anything else, and the name read", async () => {
      const d = { name: "448×998", width: 448, height: 998, touch: true, mobile: true };
      await s.device(d);
      await s.saveFailed();
      const rest = await s.app.run(BARE);
      assert.deepEqual([rest.history, rest.pill, rest.over], [2, false, []], `Undo and Redo in the bar, clear of each other, the proposal in Version history: ${J(rest)}`);
      await s.app.run(HOLD_UPLOADS);
      await s.app.run(UPLOAD);
      await s.app.until(`/^Uploading \\d+%$/.test(${SAVE}.textContent.trim())`, 15_000);
      for (const said of [null, "Uploading 100%"]) {
        if (said) await s.app.run(`((e) => { e.textContent = ${J(said)}; return true; })(${SAVE})`);
        await ways(async (dir) => {
          const m = { ...(await s.app.run(BARE)), letters: (await s.app.run(NAMED)).letters }, at = (what) => `448px, ${m.save.said}, ${dir}: ${what} (${J(m)})`;
          t.diagnostic(at("read"));
          assert.ok(m.rtl === (dir === "rtl") && /^Uploading \d+%$/.test(m.save.said) && m.save.drawn, at("the upload drawn"));
          assert.deepEqual([m.history, m.pill, m.over, m.out, m.small], [0, false, [], [], []], at("Undo and Redo put away, nothing over anything else"));
          assert.ok(m.listed && /^Version history, Rev 2, 1 proposal waiting$/.test(m.rev), at("Version history lists the proposal, and its button says one waits"));
          assert.ok(m.letters >= 4 && m.overflowX <= 1, at("the name read, four letters at the least, nothing sideways"));
        });
      }
      await s.letGo(d);
    });
    // A Side Panel has no room for an upload's words (Review 1 P2-2): read out, and the bar as it is at rest.
    for (const width of [360, 440]) {
      await t.test(`a ${width}px Side Panel, a proposal waiting and an upload running: read out, the bar as it was`, async () => {
        await s.app.run(`(localStorage.setItem("dl.panel", ${J(String(width))}), true)`);
        await s.device({ name: "1440×900", width: 1440, height: 900, touch: false, mobile: false });
        try {
          await s.open("xlsx");
          await s.press(`document.querySelector(${J(`${MAIN} .dlv-bar .dlv-beside`)})`);
          await s.app.until(`!!document.querySelector(${J(`${MAIN}[data-placement=panel] .dlv-grid td`)}) && !!${PILL} && !!document.querySelector(${J(`${MAIN} > input[type=file]`)})`, 45_000);
          await s.drawn();
          // At rest once it has come all the way in.
          await s.app.until(`((w) => { const was = window.__wide; window.__wide = w; return was === w; })(document.querySelector(${J(MAIN)}).getBoundingClientRect().left)`, 10_000);
          const rest = await s.app.run(BARE);
          assert.ok(Math.abs((await s.app.run(`document.querySelector(${J(MAIN)}).getBoundingClientRect().width`)) - width) <= 2, `the panel is ${width}px wide`);
          await s.app.run(HOLD_UPLOADS);
          await s.app.run(UPLOAD);
          await s.app.until(`/^Uploading \\d+%$/.test(${SAVE}.textContent.trim())`, 15_000);
          for (const said of [null, "Uploading 100%"]) {
            if (said) await s.app.run(`((e) => { e.textContent = ${J(said)}; return true; })(${SAVE})`);
            const m = await s.app.run(BARE), at = (what) => `a ${width}px Side Panel, ${m.save.said}: ${what} (${J(m)})`;
            t.diagnostic(at("read"));
            assert.ok(/^Uploading \d+%$/.test(m.save.said) && !m.save.drawn && m.save.live === "status polite", at("read out alone"));
            assert.deepEqual([m.over, m.out, m.name, m.parts.map(([is]) => is)], [[], [], rest.name, rest.parts.map(([is]) => is)], at("nothing over Notes or Expand, the bar as at rest"));
            // (The panel may stand a fraction of a pixel along from where it came to rest.)
            for (const [i, [is, l, r]] of m.parts.entries()) assert.ok(Math.abs(l - rest.parts[i][1]) <= 0.5 && Math.abs(r - rest.parts[i][2]) <= 0.5, at(`${is} where it was, ${J(rest.parts[i])}`));
            assert.ok(m.name > 0 && m.overflowX <= 1, at("the name read"));
          }
        } finally {
          await s.app.run(`(localStorage.removeItem("dl.panel"), true)`);
          await s.letGo({ name: "1440×900", width: 1440, height: 900, touch: false, mobile: false });
        }
      });
    }
  } finally {
    await s.close();
  }
});

test("Undo's mark points back along the way the page reads outside a deliverable too: Settings' theme builder", { skip, timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs"), was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "appearance_customization" });
  let app = null;
  try {
    app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    await app.run("(location.hash = '#/settings/appearance/builder', true)");
    await app.until("!!document.querySelector('.ap-build .ap-color')", 20_000);
    // A color said, no longer worked out: Back to auto, whose mark is Undo's.
    await app.run(`((i) => { i.focus(); i.value = "6B7487"; i.dispatchEvent(new Event("change", { bubbles: true })); return true; })(document.querySelector('.ap-color[data-token="float"] .ap-hex'))`);
    await app.until(`!!document.querySelector('.ap-color[data-token="float"] .ap-auto svg')`, 5_000);
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      const marks = await app.run(POINTS('.ap-color[data-token="float"]'));
      assert.deepEqual(marks, [["undo", dir === "rtl" ? -1 : 1]], dir);
    }
  } finally {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
    await app?.close();
  }
});
