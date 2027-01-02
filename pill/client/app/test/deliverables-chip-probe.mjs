// The probe both engines measure the Deliverable chips on (waves/active #38404): the Deliverable Surface built by Vite
// as the app builds it, under the app's own CSS and icon sprite, with a probe canvas that picks a region, a pin
// or a long-named region; what the page measures of every chip; the checks every measure holds; and a reading of a
// chip's painted face from a screenshot, its height and the curve of its ends.
//
// Used by deliverables-chip-geometry.test.mjs (Chrome) and webkit-qa/chip-geometry.mjs (Playwright's WebKit).

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { requestPath, sendFile } from "./static-files-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

/** A region whose name is longer than the Notes field is wide: its words end in an ellipsis under the ×'s reach. */
export const LONG = "Storefront awning, left bay, above the door sign";

/** What the probe canvas picks: a region, a pin (a point, no name) and a long-named region. */
export const PICKS = {
  region: { kind: "geometry", x: 0.4, y: 0.4, w: 0.2, h: 0.2 },
  pin: { kind: "geometry", x: 0.4, y: 0.4, w: 0, h: 0 },
  long: { kind: "geometry", x: 0.1, y: 0.1, w: 0.3, h: 0.2, label: LONG },
};

/**
 * The Notes field's chip as it reads for each pick (types.ts `describeSelector`, since inline image notes #49028: a
 * picture's region names its place as a token, `Box (x, y · w×h)` or `Pin (x, y)`, after the region's name cut at 32).
 * deliverables-chip-probe.test.mjs holds these to describeSelector, so a change of words fails there, with no browser.
 */
export const WORDS = {
  region: "Box (40%, 40% · 20%×20%)",
  pin: "Pin (40%, 40%)",
  long: "Storefront awning, left bay, ab… · Box (10%, 10% · 30%×20%)",
};

const ENTRY = `import { render } from "@solidjs/web";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import sprite from ${J(resolve(SRC, "design/sprite.svg") + "?raw")};

// The app's icons, as main.tsx lays them in: the ×'s mark is drawn from the sprite.
document.body.insertAdjacentHTML("afterbegin", sprite);

const ME = { kind: "member", member: "mem_1" };
const file = { id: "del_c", name: "Storefront.png", media_type: "image/png", source: { kind: "artifact", attachment: "att_c" }, scope: "owner", revision_count: 2, head_revision: "rev_2", archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
const revision = { id: "rev_2", deliverable: "del_c", seq: 2, state: "committed", parents: ["rev_1"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 10 };

/** The canvas: a quiet board that picks a region, a short-named pin or a long-named region on demand. */
function Probe(p: any) {
  return (
    <div class="t-probe" style="height:100%;display:grid;place-items:center;gap:8px;align-content:center">
      <button type="button" class="t-region" onClick={() => p.onSelectAnchor(${J(PICKS.region)})}>region</button>
      <button type="button" class="t-pin" onClick={() => p.onSelectAnchor(${J(PICKS.pin)})}>pin</button>
      <button type="button" class="t-long" onClick={() => p.onSelectAnchor(${J(PICKS.long)})}>long</button>
    </div>
  );
}
/** The probe as a file of a kind: the kind words the hint under the Notes field (a PDF's wraps under its chip). */
const probe = (kind: string) => ({ id: "probe", kind, canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: false, search: false, outline: false, compare: false, selectors: ["geometry"] }), Component: Probe });

function mount(o: any) {
  const el = document.createElement("div");
  el.innerHTML = '<div style="width:100vw;height:100vh;display:flex"><div class="t-host" style="flex:1;min-width:0;display:grid"></div></div>';
  document.body.append(el);
  const send = async () => ({});
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={file}
        revision={revision}
        placement={o.placement}
        theme={o.theme}
        me={ME}
        notes={o.notes ?? []}
        thread="thr_a"
        sendCommand={send}
        adapter={probe(o.kind ?? "image") as any}
        onSteer={async () => {}}
        notesOpen={o.notesOpen}
        fileUrl="/f"
      />
    ),
    el.querySelector(".t-host") as HTMLElement,
  );
  return { el, dispose: () => (dispose(), el.remove()) };
}

(window as any).__t = { mount };
(window as any).__ready = true;
`;

/** In the page: every chip's face, its ×'s box, the hint beside the field's chip, and what each meets. */
export const MEASURE = `(() => {
  const s = document.querySelector("section.dlv");
  const box = (r) => ({ l: +r.left.toFixed(2), t: +r.top.toFixed(2), r: +r.right.toFixed(2), b: +r.bottom.toFixed(2), w: +r.width.toFixed(2), h: +r.height.toFixed(2) });
  const shown = (el) => el.getClientRects().length > 0 && getComputedStyle(el).display !== "none" && getComputedStyle(el).visibility !== "hidden";
  const where = (c) => (c.closest(".dlv-compose-at") ? "notes" : "other");
  const over = (a, b) => ({ ox: Math.min(a.right, b.right) - Math.max(a.left, b.left), oy: Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) });
  const chips = [...s.querySelectorAll(".dlv-chip")].filter(shown).map((c) => {
    const cs = getComputedStyle(c);
    const r = c.getBoundingClientRect();
    // The face: what the chip paints, inside a clear border when it has one.
    const bt = parseFloat(cs.borderTopWidth), bb = parseFloat(cs.borderBottomWidth);
    const clear = bt > 0 && cs.borderTopColor === "rgba(0, 0, 0, 0)";
    const face = { t: r.top + (clear ? bt : 0), b: r.bottom - (clear ? bb : 0) };
    const x = c.querySelector(":scope > .dlv-chip-x");
    const xr = x?.getBoundingClientRect();
    const icon = x?.querySelector(".ic")?.getBoundingClientRect();
    const drawn = x ? !!document.getElementById((x.querySelector("use")?.getAttribute("href") ?? "#").slice(1)) : null;
    const words = c.querySelector(".dlv-chip-text");
    let misses = null;
    if (xr) {
      misses = [];
      for (const fx of [0.03, 0.5, 0.97]) for (const fy of [0.03, 0.5, 0.97]) {
        const px = xr.left + xr.width * fx, py = xr.top + xr.height * fy;
        const hit = document.elementFromPoint(px, py);
        if (!hit || !(hit === x || x.contains(hit))) misses.push({ at: [Math.round(px), Math.round(py)], hit: hit?.outerHTML.slice(0, 80) ?? null });
      }
    }
    return {
      where: where(c), text: c.textContent.replace(/\\s+/g, " ").trim(),
      box: box(r), clear, faceH: +(face.b - face.t).toFixed(2), font: cs.fontSize + "/" + cs.lineHeight,
      radii: [cs.borderTopLeftRadius, cs.borderTopRightRadius, cs.borderBottomRightRadius, cs.borderBottomLeftRadius], clip: cs.backgroundClip,
      cut: words ? words.scrollWidth > words.clientWidth + 0.5 : false, ellipsis: words ? getComputedStyle(words).textOverflow : null,
      x: xr ? box(xr) : null, drawn, iconFromEnd: icon ? +(document.documentElement.dir === "rtl" ? (icon.left + icon.width / 2) - r.left : r.right - (icon.left + icon.width / 2)).toFixed(2) : null, misses,
    };
  });
  // The kind's hint beside the field's chip: wrapped under it or not, and whether it reaches a × 's square.
  const hintEl = s.querySelector(".dlv-compose-at .dlv-compose-hint");
  const targetEl = s.querySelector(".dlv-compose-at .dlv-target");
  let hint = null;
  if (hintEl && targetEl && shown(hintEl)) {
    const hr = hintEl.getBoundingClientRect(), tr = targetEl.getBoundingClientRect();
    const xe = targetEl.querySelector(":scope > .dlv-chip-x");
    const o = xe ? over(xe.getBoundingClientRect(), hr) : null;
    hint = { box: box(hr), wrapped: hr.top >= tr.bottom - 0.5, meetsX: !!o && o.ox > 0.5 && o.oy > 0.5, overlap: o ? { ox: +o.ox.toFixed(2), oy: +o.oy.toFixed(2) } : null };
  }
  // What a chip's × meets: any other control in the surface (a field above all).
  const controls = [...s.querySelectorAll("button, a, input, textarea, select")].filter(shown);
  const meets = [];
  for (const a of s.querySelectorAll(".dlv-chip > .dlv-chip-x")) {
    if (!shown(a)) continue;
    const ar = a.getBoundingClientRect();
    for (const b of controls) {
      if (b === a || a.contains(b) || b.contains(a)) continue;
      const { ox, oy } = over(ar, b.getBoundingClientRect());
      if (ox > 0.5 && oy > 0.5) meets.push({ a: a.className, b: (b.tagName + "." + String(b.className).split(" ").join(".")).slice(0, 60), field: b.matches("input, textarea"), ox: +ox.toFixed(2), oy: +oy.toFixed(2) });
    }
  }
  // The Notes field's rows: the chip's row, the words' field under it, the gap between them as the engine lays it.
  const fieldEl = s.querySelector(".dlv-notes-field");
  let field = null;
  if (fieldEl && shown(fieldEl)) {
    const fs = getComputedStyle(fieldEl), at = fieldEl.querySelector(".dlv-compose-at"), ta = fieldEl.querySelector("textarea");
    field = { display: fs.display, rowGap: fs.rowGap, paddingTop: fs.paddingTop, alignItems: fs.alignItems, at: at ? box(at.getBoundingClientRect()) : null, words: ta ? box(ta.getBoundingClientRect()) : null, wordsMargin: ta ? getComputedStyle(ta).margin : null, wordsBorder: ta ? getComputedStyle(ta).borderTopWidth : null };
  }
  return { coarse: matchMedia("(pointer: coarse)").matches, placement: s.dataset.placement, rtl: document.documentElement.dir === "rtl", chips, hint, field, meets };
})()`;

// ------------------------------------------------------------------------------------------------ a finger's CSS
/**
 * A finger's media evaluator, whole in one function so a page can run it too (`FINGER_MEDIA_SOURCE`, webkit-qa's
 * matchMedia): nothing from outside it is read. `mediaList(list, counts)` answers a media list as a finger's engine
 * would (`all`, `not all`, or what is left for the engine to answer, a width); `answer(query, own)` is matchMedia's:
 * a query naming no pointer or hover feature goes to `own` as asked, else a boolean, or `own(<what is left>)`.
 */
export function makeFingerMedia() {
  /** What a finger's engine answers for each pointer and hover feature: coarse, any coarse, no hover anywhere. */
  const FEATURES = {
    pointer: { coarse: true, fine: false, none: false, "": true },
    "any-pointer": { coarse: true, fine: false, none: false, "": true },
    hover: { none: true, hover: false, "": false },
    "any-hover": { none: true, hover: false, "": false },
  };
  const COUNT_AS = { pointer: "coarse", "any-pointer": "coarse", hover: "hover", "any-hover": "hover" };
  const NAMES = /\b(any-)?(pointer|hover)\b/i;

  /** Splits at the top level only (never inside parentheses): a list's commas. */
  function topLevel(text, at) {
    const out = [];
    let depth = 0, from = 0;
    for (let i = 0; i < text.length; i++) {
      const ch = text[i];
      if (ch === "(") depth++;
      else if (ch === ")") depth--;
      else if (depth === 0 && at(ch)) (out.push(text.slice(from, i)), (from = i + 1));
    }
    out.push(text.slice(from));
    return out;
  }
  /** A condition's tokens: each top-level `( … )` group whole, and the words between them (`not`, `and`, `screen`, …). */
  function tokens(text) {
    const out = [];
    let i = 0;
    while (i < text.length) {
      if (/\s/.test(text[i])) { i++; continue; }
      if (text[i] === "(") {
        let depth = 0, j = i;
        for (; j < text.length; j++) {
          if (text[j] === "(") depth++;
          else if (text[j] === ")" && --depth === 0) break;
        }
        out.push(text.slice(i, j + 1));
        i = j + 1;
      } else {
        const m = /^[^\s(]+/.exec(text.slice(i));
        out.push(m[0]);
        i += m[0].length;
      }
    }
    return out;
  }
  /** A known answer (`true`/`false`) or the words still to ask the engine (`s`), grouped in parentheses when compound. */
  const known = (v) => ({ v });
  const asked = (s, compound = false) => ({ v: null, s, compound });
  const operand = (r) => (r.v === null && r.compound ? `(${r.s})` : r.s);
  const not = (r) => (r.v === null ? asked(`not ${operand(r)}`, true) : known(!r.v));
  function chain(parts, op) {
    const stop = op === "and" ? false : true;
    if (parts.some((r) => r.v === stop)) return known(stop);
    const left = parts.filter((r) => r.v === null);
    if (!left.length) return known(!stop);
    return left.length === 1 ? left[0] : asked(left.map(operand).join(` ${op} `), true);
  }
  /** One `( … )`: a pointer or hover feature answered as a finger's, a nested condition, or anything else left asked. */
  function inParens(group, counts) {
    const inner = group.slice(1, -1).trim();
    if (inner.startsWith("(") || /^not\s*\(/i.test(inner)) {
      const r = condition(tokens(inner), counts);
      return r.v === null && r.compound ? asked(`(${r.s})`) : r;
    }
    const m = /^(any-pointer|any-hover|pointer|hover)\s*(?::\s*([a-z]+))?$/i.exec(inner);
    if (!m) return asked(group);
    const name = m[1].toLowerCase(), value = (m[2] ?? "").toLowerCase();
    const answer = FEATURES[name][value];
    if (answer === undefined) return asked(group);
    if (counts) {
      const key = name.endsWith("pointer") && value !== "coarse" && value !== "" ? "fine" : COUNT_AS[name];
      counts[key] = (counts[key] ?? 0) + 1;
    }
    return known(answer);
  }
  /** `not (a)`, `(a) and (b) …` or `(a) or (b) …`, as Media Queries 4 writes a condition. */
  function condition(toks, counts) {
    if (toks[0]?.toLowerCase() === "not") return not(inParens(toks[1], counts));
    const parts = [], ops = new Set();
    toks.forEach((t, i) => (i % 2 ? ops.add(t.toLowerCase()) : parts.push(inParens(t, counts))));
    return chain(parts, ops.has("or") ? "or" : "and");
  }
  /** One query of a media list: a condition, or `[not|only] <type> [and <condition>]`. */
  function query(text, counts) {
    const toks = tokens(text.trim());
    if (!toks.length) return known(true);
    if (toks[0].startsWith("(") || (toks[0].toLowerCase() === "not" && toks[1]?.startsWith("("))) return condition(toks, counts);
    let i = 0;
    const lead = /^(not|only)$/i.test(toks[0]) ? toks[i++].toLowerCase() : "";
    const type = toks[i++].toLowerCase();
    const rest = toks[i]?.toLowerCase() === "and" ? condition(toks.slice(i + 1), counts) : known(true);
    const both = chain([type === "all" ? known(true) : asked(type), rest], "and");
    if (lead === "not") return both.v === null ? asked(`not ${type === "all" ? "all and " + operand(rest) : both.s}`) : known(!both.v);
    if (both.v === null && lead === "only") return asked(`only ${both.s}`);
    return both;
  }
  /** A whole media list: its queries each answered, any one true makes it `all`, all false `not all`. */
  function mediaList(list, counts) {
    const qs = topLevel(list, (c) => c === ",").map((q) => query(q, counts));
    if (qs.some((r) => r.v === true)) return "all";
    const left = qs.filter((r) => r.v === null);
    return left.length ? left.map((r) => r.s).join(", ") : "not all";
  }
  /** matchMedia's answer under a finger: `own` asked only what a finger leaves to the engine. */
  function answer(q, own) {
    const s = String(q);
    if (!NAMES.test(s)) return own(s);
    const r = mediaList(s);
    return r === "all" ? true : r === "not all" ? false : own(r);
  }
  return { NAMES, mediaList, answer };
}
const fingerMedia = makeFingerMedia();
/** The evaluator as source a page runs: `(<FINGER_MEDIA_SOURCE>)()` gives `{ mediaList, answer }`. */
export const FINGER_MEDIA_SOURCE = makeFingerMedia.toString();
/** A media list as a finger's engine answers it: `all`, `not all`, or what is left for the engine. */
export const fingerMediaList = (list, counts) => fingerMedia.mediaList(list, counts);
/** matchMedia's `matches` under a finger, `own(query)` answering what a finger leaves to the engine. */
export const fingerMatches = (q, own) => fingerMedia.answer(q, own);

/**
 * The CSS as a finger's engine reads it, whatever the engine says: every `@media` list naming a pointer or hover
 * feature is answered as a finger's (`pointer:coarse`, `any-pointer:coarse` and `hover:none`, `any-hover:none` true;
 * `fine`, `none` pointers and `hover:hover` false) wherever in the list or the condition the feature stands, negated,
 * joined by `and`/`or`, or one of a comma's queries; what else it asks (a width) is left for the engine to answer.
 * Comments and strings are read as CSS reads them: an `@media` named in a comment or a string is no rule, a comment
 * inside a rule's list is no part of it, and a `/*` inside a string opens no comment. `counts` (optional) tallies the
 * features answered: `coarse` (a coarse pointer), `fine` (a fine or no pointer), `hover` (any hover feature).
 */
export function rewriteMediaForCoarse(css, counts) {
  const n = css.length;
  const stringEnd = (j) => {
    const q = css[j];
    for (j++; j < n && css[j] !== q && css[j] !== "\n"; j++) if (css[j] === "\\") j++;
    return Math.min(n, j + 1);
  };
  const commentEnd = (j) => {
    const e = css.indexOf("*/", j + 2);
    return e < 0 ? n : e + 2;
  };
  let out = "";
  let i = 0;
  while (i < n) {
    const c = css[i];
    if (c === '"' || c === "'") {
      const e = stringEnd(i);
      out += css.slice(i, e);
      i = e;
    } else if (c === "/" && css[i + 1] === "*") {
      const e = commentEnd(i);
      out += css.slice(i, e);
      i = e;
    } else if (c === "@" && /^@media(?![\w-])/i.test(css.slice(i, i + 8))) {
      // The rule's list, up to its `{` (a `;` first: no block, left as written), comments read as a space.
      let j = i + 6, list = "";
      while (j < n && css[j] !== "{" && css[j] !== ";") {
        if (css[j] === '"' || css[j] === "'") {
          const e = stringEnd(j);
          list += css.slice(j, e);
          j = e;
        } else if (css[j] === "/" && css[j + 1] === "*") {
          j = commentEnd(j);
          list += " ";
        } else list += css[j++];
      }
      if (css[j] === "{" && fingerMedia.NAMES.test(list)) {
        out += `@media ${fingerMedia.mediaList(list, counts)}{`;
        i = j + 1;
      } else {
        out += css.slice(i, j);
        i = j;
      }
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

/**
 * Builds the probe with Vite as the app builds it and serves it. `forceCoarse`: the app's CSS as a finger's engine
 * reads it whatever the engine says (`rewriteMediaForCoarse`: its coarse rules on, its hover and fine ones off), for an
 * engine that cannot say it is under a finger (Playwright's WebKit on Linux).
 */
export async function serveProbe({ forceCoarse = false } = {}) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlchip-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlchip-out-"));
  let server;
  const close = async () => {
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  const forced = { coarse: 0, hover: 0, fine: 0 };
  const finger = {
    name: "pill-test-finger",
    enforce: "pre",
    transform(code, id) {
      if (!forceCoarse || !/\.css($|\?)/.test(id)) return null;
      return rewriteMediaForCoarse(code, forced);
    },
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [finger, solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      // CSS through Lightning CSS at the app's target, as the app's build does (a rule it would lower, `:dir()`, lowered here too).
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false, cssMinify: "lightningcss" },
    });
    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
  } catch (e) {
    await close();
    throw e;
  }
  return { url: `http://127.0.0.1:${server.address().port}/`, close, forced };
}

const ME = { kind: "member", member: "mem_1" };
export const DRAFT = { id: "dnt_1", deliverable: "del_c", revision: "rev_2", selector: { kind: "whole" }, body: "Brighten the awning", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1 };

export const FACE = 28;
/** Nothing moving: the phone's Notes sheet risen (`u-up`, 320ms), every transition ended. */
export const SETTLED = `document.getAnimations().every((a) => a.playState !== "running")`;
export const near = (a, b, tol = 1) => Math.abs(a - b) <= tol;

/** The checks every measure holds, a mouse's or a finger's, in either engine. */
export function holds(got, ctx) {
  const say = (m) => `${ctx}: ${m}`;
  for (const c of got.chips) {
    assert.ok(near(c.faceH, FACE), say(`"${c.text}" (${c.where}) paints a ${FACE}px face, not ${c.faceH}: ${J(c)}`));
    assert.equal(c.font, "12px/16px", say(`"${c.text}" (${c.where}) in --u-t-small: ${c.font}`));
    if (c.clear) {
      // A face inside a clear border is painted only inside it, its ends 14px round (the border's 8px off 22px).
      assert.equal(c.clip, "padding-box", say(`"${c.text}" paints inside its clear border: background-clip ${c.clip}`));
      for (const r of c.radii) assert.equal(r, "14px 22px", say(`"${c.text}"'s corners are 14px across, 22px down: ${J(c.radii)}`));
    }
    if (c.cut) assert.equal(c.ellipsis, "ellipsis", say(`"${c.text}" ends in an ellipsis when cut`));
    if (!c.x) continue;
    const x = c.x;
    if (got.coarse) {
      assert.ok(x.w >= 44 - 0.01 && x.h >= 44 - 0.01, say(`"${c.text}"'s × is a 44 by 44 press: ${J(x)}`));
      assert.deepEqual(c.misses, [], say(`every point of "${c.text}"'s × is the ×'s`));
    }
    // Flush with the chip's inline end, never past its start: inside the chip's inline bounds.
    assert.ok(x.l >= c.box.l - 0.5 && x.r <= c.box.r + 0.5, say(`"${c.text}"'s × stays inside its chip across: × ${J(x)}, chip ${J(c.box)}`));
    if (got.rtl) assert.ok(near(x.l, c.box.l, 0.5), say(`"${c.text}"'s × is flush with the chip's inline end (left): ${x.l} vs ${c.box.l}`));
    else assert.ok(near(x.r, c.box.r, 0.5), say(`"${c.text}"'s × is flush with the chip's inline end: ${x.r} vs ${c.box.r}`));
    assert.equal(c.drawn, true, say(`"${c.text}"'s × mark is drawn (the sprite's symbol is in the page)`));
    assert.ok(c.iconFromEnd >= 8 - 0.5 && c.iconFromEnd <= 10.5, say(`"${c.text}"'s × mark is centred 8–10px from the chip's end: ${c.iconFromEnd}`));
  }
  if (got.hint) assert.ok(!got.hint.meetsX, say(`the hint reaches into the ×'s square: ${J(got.hint)}`));
  for (const m of got.meets) {
    if (m.field) assert.fail(say(`a chip's press meets a field: ${J(m)}`));
    assert.ok(!(m.ox > 4 && m.oy > 4), say(`a chip's press overlaps another control past 4px: ${J(m)}`));
  }
}

// ------------------------------------------------------------------------------------------------ the painted face
/** An 8-bit RGB or RGBA PNG (as Chrome and WebKit shoot them), its pixels. */
export function decodePng(buf) {
  let p = 8, w = 0, h = 0, type = 0, depth = 0, interlace = 0;
  const idat = [];
  while (p < buf.length) {
    const len = buf.readUInt32BE(p);
    const kind = buf.toString("latin1", p + 4, p + 8);
    const data = buf.subarray(p + 8, p + 8 + len);
    if (kind === "IHDR") [w, h, depth, type, interlace] = [data.readUInt32BE(0), data.readUInt32BE(4), data[8], data[9], data[12]];
    if (kind === "IDAT") idat.push(data);
    p += 12 + len;
  }
  if (depth !== 8 || (type !== 2 && type !== 6) || interlace) throw new Error(`a PNG this reads not: depth ${depth}, type ${type}, interlace ${interlace}`);
  const bpp = type === 6 ? 4 : 3;
  const raw = inflateSync(Buffer.concat(idat));
  const stride = w * bpp;
  const px = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)];
    const row = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    for (let i = 0; i < stride; i++) {
      const a = i >= bpp ? px[y * stride + i - bpp] : 0;
      const b = y > 0 ? px[(y - 1) * stride + i] : 0;
      const c = y > 0 && i >= bpp ? px[(y - 1) * stride + i - bpp] : 0;
      let v = row[i];
      if (f === 1) v += a;
      else if (f === 2) v += b;
      else if (f === 3) v += (a + b) >> 1;
      else if (f === 4) {
        const q = a + b - c, pa = Math.abs(q - a), pb = Math.abs(q - b), pc = Math.abs(q - c);
        v += pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      px[y * stride + i] = v & 255;
    }
  }
  return { w, h, at: (x, y) => [px[y * stride + x * bpp], px[y * stride + x * bpp + 1], px[y * stride + x * bpp + 2]] };
}

/**
 * A chip's painted face, read from a shot of a box `w` CSS px wide whose face starts `top` px down and is `h` px tall,
 * each pixel weighed by how much of the face covers it (its distance from the ground over the face's): the face's
 * height through its middle, and what each end lacks of a square end (CSS px²): a 28px pill's round end lacks
 * (4 − π)·14²/2 ≈ 84.1, an end whose corners are 22px across lacks ≈ 132. Read by area, so where the box's edges
 * fall between device pixels does not matter: the shot takes 2px of ground beside each end (`faceW` the face's
 * own width, `w` the shot's). The ground is read 1.5px above the face's middle, the face in its
 * padding clear of the words; only the rows from 1.5px above the face to 1.5px under it are read, each column
 * against its own ground (`groundOf`).
 */
export function faceProfile(png, { w, top, h, faceW = w }) {
  const img = decodePng(png);
  const dsf = img.w / w;
  const dist = (a, b) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
  const row = (css) => Math.min(img.h - 1, Math.max(0, Math.floor(css * dsf)));
  const ground = img.at(Math.floor(img.w / 2), row(top - 1.5));
  const face = img.at(Math.round(5 * dsf), row(top + h / 2));
  const contrast = dist(face, ground);
  const [y0, y1] = [row(top - 1.5), row(top + h + 1.5)];
  // Each column against its own ground (1.5px above the face, else 1.5px under it): a ground that is not one colour
  // across the shot (a right-to-left layout's edge, a rule's end) never reads as face. A column whose ground does not
  // stand from the face (under 6) is read against the middle's.
  const groundOf = (col) => {
    for (const g of [img.at(col, y0), img.at(col, y1)]) if (dist(face, g) >= 6) return [g, dist(face, g)];
    return [ground, contrast];
  };
  const height = (col) => {
    const [g, c] = groundOf(col);
    let n = 0;
    for (let y = y0; y <= y1; y++) n += Math.min(1, dist(img.at(col, y), g) / Math.max(1, c));
    return n / dsf;
  };
  // Only the columns inside the chip's own box: what stands beside it (a capsule's round edge) is no part of its face.
  const lead = (w - faceW) / 2;
  const cols = Array.from({ length: img.w }, (_, c) => ((c + 0.5) / dsf >= lead && (c + 0.5) / dsf <= lead + faceW ? height(c) : 0));
  // Split at the face's own middle (its columns' centroid, between device pixels as it falls), never the shot's.
  const total = cols.reduce((t, v) => t + v, 0);
  const mid = cols.reduce((t, v, c) => t + v * (c + 0.5), 0) / Math.max(1e-9, total);
  const k = Math.floor(mid);
  const before = (cols.slice(0, k).reduce((t, v) => t + v, 0) + (mid - k) * cols[k]) / dsf;
  const lacks = (got) => +((FACE * faceW) / 2 - got).toFixed(1);
  return { dsf: +dsf.toFixed(3), contrast, ground, face, middle: +cols[k].toFixed(2), lacks: { start: lacks(before), end: lacks(total / dsf - before) } };
}

/** The box to shoot for a chip's face: its border box with 2px beside it and 4px above and below, and where its face lies. */
export function faceShot(c) {
  const inset = c.clear ? (c.box.h - c.faceH) / 2 : 0;
  return { clip: { l: c.box.l - 2, t: c.box.t - 4, w: c.box.w + 4, h: c.box.h + 8 }, at: { w: c.box.w + 4, faceW: c.box.w, top: 4 + inset, h: c.faceH } };
}

/** The face is a 28px pill with round ends: each end lacks what a 14px half circle lacks of a square, within 20px². */
export const ROUND_END = +(((4 - Math.PI) * (FACE / 2) ** 2) / 2).toFixed(1);
export function holdsFace(f, ctx) {
  const say = (m) => `${ctx}: ${m}`;
  assert.ok(f.contrast >= 6, say(`the face stands from its ground enough to read: ${J(f)}`));
  assert.ok(near(f.middle, FACE, 1.5), say(`the face is ${FACE}px through its middle: ${J(f)}`));
  for (const side of ["start", "end"]) assert.ok(near(f.lacks[side], ROUND_END, 20), say(`its ${side} is a 14px half circle: it lacks ${f.lacks[side]}px² of a square end, a half circle ${ROUND_END}: ${J(f)}`));
}

// ------------------------------------------------------------------------------------------------ a note's pins
/**
 * Notes' pins as the PDF and Image adapters lay them (adapters.css, the app's own, under the app's own border-box reset,
 * board9a.css): on a PDF page a 37px box (a line) and the page's own pin; on a picture zoomed to 50% (`--dla-zoom`, its
 * pins counter-scaled) a small box and a point; on a picture zoomed in to 300% a box and a point numbered 12 (two
 * digits, wider than 22px: #44943 M-b). And close together, where one note's press could take another's tap: two boxes
 * on consecutive 18px lines of the page, and two points 16px apart on the picture, the later one of each resolved (its
 * fade never a layer that lifts its reach over the earlier one's paint, #44943 N2). `placement` is the surface's
 * (`mobile`: a phone's, whose pins paint 22px too).
 */
export const pinsProbe = (placement = null) => `(() => {
  window.__m?.dispose(); window.__m = null;
  document.querySelector(".t-pins")?.remove();
  const el = document.createElement("div");
  el.className = "t-pins";
  el.style.cssText = "position:fixed;inset:0;z-index:2147483647";
  const pin = (cls, shape, n, style = "", more = "") => '<button type="button" class="dla-pin ' + cls + '" data-shape="' + shape + '"' + more + ' style="' + style + '" aria-label="Note ' + n + '"><span class="dla-pin-n">' + n + '</span></button>';
  el.innerHTML = '<style>.t-pins *,.t-pins *::before,.t-pins *::after{box-sizing:border-box}</style><div class="dla"${placement ? ` data-placement="${placement}"` : ""} style="position:relative;height:100%">'
    + '<div class="dla-pdf-page" style="position:absolute;left:60px;top:80px;width:360px;height:480px"><div class="dla-marks">'
    + pin("t-box", "box", 1, "left:15%;top:40%;width:50%;height:37px") + pin("t-page", "page", 2)
    + pin("t-l1", "box", 5, "left:10%;top:70%;width:60%;height:18px") + pin("t-l2", "box", 6, "left:10%;top:calc(70% + 18px);width:60%;height:18px", " data-resolved")
    + '</div></div>'
    + '<div style="position:absolute;left:470px;top:80px;width:300px;height:300px;overflow:hidden"><div class="dla-stage" style="top:0;left:0;width:600px;height:600px;transform-origin:0 0;transform:scale(.5);--dla-zoom:.5"><div class="dla-marks">'
    + pin("t-zbox", "box", 3, "left:20%;top:30%;width:40%;height:33px") + pin("t-point", "point", 4, "left:60%;top:70%")
    + pin("t-p1", "point", 7, "left:120px;top:480px") + pin("t-p2", "point", 8, "left:152px;top:480px", " data-resolved")
    + '</div></div></div>'
    + '<div style="position:absolute;left:470px;top:420px;width:300px;height:200px;overflow:hidden"><div class="dla-stage" style="top:0;left:0;width:100px;height:66px;transform-origin:0 0;transform:scale(3);--dla-zoom:3"><div class="dla-marks">'
    + pin("t-z3box", "box", 9, "left:10px;top:12px;width:20px;height:10px") + pin("t-zpoint", "point", 12, "left:65px;top:40px")
    + '</div></div></div></div>';
  document.body.append(el);
  return true;
})()`;
export const PINS = pinsProbe();

/** The pins alone in their space, whose whole 44 square is theirs; and the ones close together. */
export const LONE_PINS = ["box", "page", "zbox", "point", "z3box", "zpoint"];
export const CLOSE_PINS = ["l1", "l2", "p1", "p2"];

/**
 * Each pin: its box, its number's painted box and its middle against where it should stand (on a point, on the page
 * pin's spot, a box's number 10% of itself in from its inner corner and up: translate -40% -60%), what its reaches
 * paint, the points of a 44 square (on its number, on its box) that are not its own, what a tap at its painted number's
 * middle and its box's middle takes, and how a resolved one fades.
 */
export const PIN_HITS = `(() => {
  const two = (v) => +v.toFixed(2);
  const of = (x, y) => { const hit = document.elementFromPoint(x, y); return { pin: hit?.closest(".dla-pin") ?? null, name: hit ? String(hit.className || hit.tagName).slice(0, 40) : null }; };
  const out = {};
  for (const name of ${JSON.stringify(["box", "page", "zbox", "point", "z3box", "zpoint", "l1", "l2", "p1", "p2"])}) {
    const pin = document.querySelector(".t-pins .t-" + name), n = pin.querySelector(".dla-pin-n");
    const pr = pin.getBoundingClientRect(), nr = n.getBoundingClientRect();
    const na = getComputedStyle(n, "::after"), pb = getComputedStyle(pin, "::before"), pa = getComputedStyle(pin, "::after");
    const grid = (cx, cy) => {
      const misses = [];
      for (const fx of [-0.47, -0.25, 0, 0.25, 0.47]) for (const fy of [-0.47, -0.25, 0, 0.25, 0.47]) {
        const x = cx + 44 * fx, y = cy + 44 * fy, h = of(x, y);
        if (h.pin !== pin) misses.push({ at: [two(x), two(y)], hit: h.pin ? h.pin.className : h.name });
      }
      return misses;
    };
    const tap = (x, y) => { const h = of(x, y); return { at: [two(x), two(y)], own: h.pin === pin, hit: h.pin ? h.pin.className : h.name }; };
    const nx = nr.left + nr.width / 2, ny = nr.top + nr.height / 2, bx = pr.left + pr.width / 2, by = pr.top + pr.height / 2;
    const cs = getComputedStyle(pin), zoom = parseFloat(cs.getPropertyValue("--dla-zoom")) || 1, bw = parseFloat(cs.borderLeftWidth) * zoom;
    const boxed = pin.dataset.shape === "box";
    const should = boxed ? [pr.left + bw + nr.width * 0.1, pr.top + bw - nr.height * 0.1] : [pr.left, pr.top];
    out[name] = {
      n: n.textContent, pin: { w: two(pr.width), h: two(pr.height) }, badge: { w: two(nr.width), h: two(nr.height) },
      stands: { at: [two(nx), two(ny)], should: should.map(two) },
      fade: { pin: cs.opacity, number: getComputedStyle(n).opacity, resolved: pin.hasAttribute("data-resolved") },
      reach: { before: pb.content, after: pa.content, numberAfter: na.content, paints: [pb, pa].filter((c) => c.content !== "none").map((c) => [c.backgroundColor, c.borderTopWidth, c.boxShadow, c.outlineStyle].join(" ")) },
      onBadge: grid(nx, ny), onBox: pr.width > 0 ? grid(bx, by) : null,
      tapNumber: tap(nx, ny), tapBox: pr.width > 0 ? tap(bx, by) : null,
    };
  }
  return { coarse: matchMedia("(pointer: coarse)").matches, rtl: document.documentElement.dir === "rtl", placement: document.querySelector(".t-pins .dla").dataset.placement ?? null, pins: out };
})()`;

/**
 * What every pin holds, a mouse's or a finger's, in either engine, in either direction, on a phone as elsewhere: its
 * number painted 22px tall and 22 across (a two-digit one a little wider, never a 44px blob), standing where it should
 * (on its point, off its box's corner) at any zoom; a resolved one fades its paint, never the pin as a layer; a tap on a
 * painted number or box is its own note's (the close ones' too, a resolved later one's reach included); under a finger a
 * lone pin's whole 44 square on its number and on its box is its own, its reaches painting nothing; under a mouse it has
 * no reach.
 */
export function holdsPinHits(got, ctx) {
  const say = (m) => `${ctx}: ${m}`;
  for (const [name, p] of Object.entries(got.pins)) {
    const wide = p.n.length > 1;
    assert.ok(near(p.badge.h, 22, 1) && (wide ? p.badge.w >= 22 && p.badge.w <= 32 : near(p.badge.w, 22, 1)), say(`${name}'s number is painted 22px tall${wide ? ", a little wider for two digits" : " by 22"}: ${J(p.badge)}`));
    assert.ok(near(p.stands.at[0], p.stands.should[0], 1.5) && near(p.stands.at[1], p.stands.should[1], 1.5), say(`${name}'s number stands where it should: ${J(p.stands)}`));
    if (p.fade.resolved) assert.deepEqual([p.fade.pin, p.fade.number], ["1", "0.55"], say(`resolved ${name} fades its number, never the pin as a layer: ${J(p.fade)}`));
    assert.ok(p.tapNumber.own, say(`a tap on ${name}'s painted number is its own: ${J(p.tapNumber)}`));
    if (p.tapBox) assert.ok(p.tapBox.own, say(`a tap on ${name}'s painted box is its own: ${J(p.tapBox)}`));
    if (got.coarse) {
      assert.equal(p.reach.before, '""', say(`${name} reaches past its number under a finger`));
      for (const paint of p.reach.paints) assert.equal(paint, "rgba(0, 0, 0, 0) 0px none none", say(`${name}'s reach paints nothing: ${J(p.reach)}`));
    } else assert.deepEqual([p.reach.before, p.reach.after, p.reach.numberAfter], ["none", "none", "none"], say(`under a mouse ${name} presses only what it paints: ${J(p.reach)}`));
  }
  assert.ok(near(got.pins.box.pin.h, 37, 1), say(`a 37px box on the PDF page: ${J(got.pins.box.pin)}`));
  assert.ok(got.pins.zbox.pin.h < 44 - 10 && got.pins.l1.pin.h < 44 - 10, say(`boxes under 44px: ${J([got.pins.zbox.pin, got.pins.l1.pin])}`));
  for (const name of LONE_PINS) {
    const p = got.pins[name];
    if (got.coarse) {
      assert.deepEqual(p.onBadge, [], say(`every point of a 44 square on ${name}'s number is its own`));
      if (p.onBox) assert.deepEqual(p.onBox, [], say(`every point of a 44 square on ${name}'s box is its own`));
    } else assert.ok(p.onBadge.length > 0, say(`under a mouse the 44 square around ${name}'s number is not all its own`));
  }
}
