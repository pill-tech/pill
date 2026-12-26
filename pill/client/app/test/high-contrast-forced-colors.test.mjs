// Windows' High Contrast (`forced-colors: active`) paints every fill one colour: the kit's segmented control, the page
// shown in Settings' list and the kit's buttons lost what told them apart (itm_01MAFQ4Y36EQ88WDZ1E73Z93HA). There each
// takes the system's own colours: a choice made and the page shown are its selection, a button and a track keep an edge.
// A field (the kit's, an ask's) and an ask's project icon keep an edge too, and a field inside a pill of its own (a count,
// a secret, Assistant's Fresh after) gives it to the pill (itm_01MAGEW14AZVZ9YQVBR7EQX9KC). So do a search and the older
// field pills, a sheet, and the Assistant's filled buttons; and the main navigation's open one is the system's selection,
// with all that stands on it (itm_01MAG47ZYRV4KQ5QDE9N185AMJ).
// Never by an outline (no-focus-outline.css takes those off whatever has the focus), never outside the media query. Read
// from the stylesheets, then (CHROME set) from the running app, at rest and focused.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { COMPOSER, HARNESS, MODES, SETUP, VIEW, VIEWS, at, atScene, media, openComposer, openSetup, openView, OPEN_DISCUSSION, away, hover, mouse, scenes, seedScenes, seedView, wait } from "./high-contrast-forced-colors-shots.mjs";
import { ROUTES, seed } from "./input-counter-sizing.mjs";
import { askOf, cmd, madeId, seedAsks } from "./asks-interactive-world.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const J = JSON.stringify;
const live = !!process.env.CHROME;
/** A sheet's `@media (forced-colors: active)` blocks that name `own`, and the sheet without any such block. */
function sheet(file, own) {
  const css = readFileSync(resolve(SRC, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const blocks = /@media \(forced-colors: active\) \{[\s\S]*?\n\}/g;
  return { forced: (css.match(blocks) ?? []).filter((b) => own.test(b)), rest: css.replace(blocks, "") };
}
const SHEETS = [
  ["design/unified.css", /\.u-btn|\.u-seg/, 2],
  ["design/unified.css", /\.u-input/, 1],
  ["design/unified.css", /\.u-row|\.u-search|\.u-sheet-in/, 3],
  ["design/asks-interactive.css", /\.aki-(?:in|icon)/, 1],
  ["design/settings2.css", /\[aria-current="page"\]/, 2],
  ["design/settings2.css", /\.us-step/, 1],
  ["design/settings-next.css", /\.us-side-ic/, 1],
  ["design/assistant.css", /\.lnnum/, 1],
  ["design/secret.css", /\.um-secret-box/, 1],
  ["sidebar-pages/kit.css", /\.u-btn|\.u-seg/, 2],
  ["design/app.css", /\.rail>button\[aria-current\]/, 1],
  ["shell/dock.css", /\.u-dock-b\[aria-current="page"\]/, 1],
  ["design/in-app.css", /\.ia-card\[aria-current="true"\]/, 1],
  ["design/assistant.css", /\.ait\[aria-current\]/, 1],
  ["design/forms.css", /\.fld/, 1],
  ["runs/runs2.css", /\.rt-days/, 1],
];

test("the system's colours are named only under forced colors, on elements that opt out of the forced ones", () => {
  for (const [file, own, blocks] of SHEETS) {
    const { forced, rest } = sheet(file, own);
    assert.equal(forced.length, blocks, file);
    for (const b of forced) {
      assert.match(b, /forced-color-adjust: none;/, file);
      assert.doesNotMatch(b, /outline/, `${file}: an outline goes with the focus`);
      assert.doesNotMatch(b, /#[0-9a-f]{3,8}\b|rgba?\(/i, `${file}: the system's colours alone`);
    }
    assert.doesNotMatch(rest, /forced-color-adjust|\b(?:ButtonFace|ButtonText|ButtonBorder|HighlightText|GrayText)\b/, file);
  }
});

test("the app's button draws its edge inside its fill, never as a border: a finger's 36-in-44 pill keeps its clear one", () => {
  const [btn] = sheet("design/unified.css", /\.u-btn/).forced;
  assert.match(btn, /\.u-btn:not\(\.quiet\) \{\s*box-shadow: inset 0 0 0 1px var\(--u-rule\);/);
  assert.doesNotMatch(btn, /(?:^|[\s;])(?:border|height|padding|min-height)[\w-]*:/);
});

test("a field draws its edge inside its fill, moves nothing, and says its placeholder and its dead state in the system's grey", () => {
  for (const [file, field] of [["design/unified.css", ".u-input"], ["design/asks-interactive.css", ".aki-in"]]) {
    const [block] = sheet(file, new RegExp(`\\${field}`)).forced;
    const of = (sel) => [...block.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter((m) => m[1].split(",").some((s) => s.trim() === sel)).map((m) => m[2]).join(" ");
    assert.match(of(field), /background: Field;\s*color: FieldText;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/, file);
    assert.match(of(`${field}::placeholder`), /color: GrayText;\s*opacity: 1;/, file);
    assert.match(of(`${field}:disabled`), /color: GrayText;\s*box-shadow: inset 0 0 0 1px GrayText;\s*opacity: 1;/, file);
    assert.doesNotMatch(block, /(?:^|[\s;])(?:border|height|width|padding|margin|min-|max-)[\w-]*:/, `${file}: nothing moves`);
  }
  // Voice's text areas outweigh the field's own fill with the page's control: that tone is the system's there too.
  assert.match(sheet("design/dictation.css", /^/).rest, /textarea\.u-input\.u-set-area \{[^}]*background: var\(--u-control-g\);/);
  assert.match(sheet("design/unified.css", /\.u-input/).forced[0], /\.u-input \{[^}]*--u-control-g: Field;/);
});

test("a field inside a pill of its own gives the pill its one edge, said where the pill is drawn", () => {
  for (const [file, pill, field] of [["design/settings2.css", ".us-step", ".us-step > .us-step-n.us-step-n"], ["design/assistant.css", ".lnnum", ".asx .lnnum .u-input"], ["design/secret.css", ".um-secret-box", ".um-secret-box .um-secret-in.u-input"]]) {
    const [block] = sheet(file, new RegExp(`\\${pill}`)).forced;
    const of = (sel) => [...block.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter((m) => m[1].trim() === sel).map((m) => m[2]).join(" ");
    assert.match(of(pill), /forced-color-adjust: none;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/, file);
    assert.match(of(field), /^\s*box-shadow: none;\s*$/, file);
    assert.doesNotMatch(block, /(?:^|[\s;])(?:border|height|width|padding|margin|min-|max-)[\w-]*:/, `${file}: nothing moves`);
  }
});

test("a View's track takes its edge from its padding: the kit draws no shadow", () => {
  const { forced, rest } = sheet("sidebar-pages/kit.css", /\.u-seg/);
  assert.match(rest, /\.u-seg \{[^}]*padding: 2px;/);
  assert.match(forced[0], /\.u-seg \{[^}]*padding: 1px; border: 1px solid ButtonBorder;/);
  assert.doesNotMatch(forced.join(), /box-shadow/);
});

test("a sheet's edge is a border on the sheet alone: what is in it still takes the forced colours", () => {
  const [edge] = sheet("design/unified.css", /\.u-sheet-in/).forced;
  assert.match(edge, /html:not\(\[data-u-at="phone"\]\) \.u-sheet-in \{\s*border: 1px solid CanvasText;\s*\}/);
  assert.match(edge, /html\[data-u-at="phone"\] \.u-sheet-in \{\s*border-top: 1px solid CanvasText;\s*\}/);
  // It is inherited: on the sheet it would take the forced colours off all it holds.
  for (const [, sel] of edge.matchAll(/([^{}]+)\{[^{}]*forced-color-adjust: none;/g)) assert.match(sel.trim(), /\.u-grab$/);
});

test("a search's and an older field's hairline is drawn inside its fill, never as a border; a sheet's search has it on the layer that paints its fill", () => {
  const [search] = sheet("design/unified.css", /\.u-search/).forced;
  assert.match(search, /\.u-search \{[^}]*forced-color-adjust: none;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/);
  assert.match(search, /\.u-sheet-b > \.u-search \{\s*box-shadow: none;\s*\}\s*\.u-sheet-b > \.u-search::after \{\s*box-shadow: inset 0 0 0 1px ButtonBorder;/);
  const [older] = sheet("design/forms.css", /\.fld/).forced;
  assert.match(older, /box-shadow: inset 0 0 0 1px var\(--u-rule\);/);
  for (const b of [search, older]) assert.doesNotMatch(b, /(?:^|[\s;])(?:border|height|padding|min-height)[\w-]*:/);
});

test("the Assistant's filled quiet button keeps a filled button's hairline, its link on none", () => {
  const [btn] = sheet("design/assistant.css", /\.lnv/).forced;
  assert.match(btn, /\.asx \.lnv>\.u-btn\.quiet:not\(\.lnlink\) \{\s*box-shadow: inset 0 0 0 1px var\(--u-rule\);\s*\}/);
});

test("a harness's Source is the kit's choice alone: the older `.seg` beside it padded it 4px across and 2px down", () => {
  assert.match(readFileSync(resolve(SRC, "settings/Harnesses.tsx"), "utf8"), /<SegmentedControl class="u-seg hx-seg"/);
});

test("the open rail tile is its fill alone: no bar beside it; a drag's landing mark stays", () => {
  const [rail] = sheet("design/app.css", /\.rail>button\[aria-current\]/).forced;
  assert.match(rail, /\.rail>button\[aria-current\]:not\(\.dpb\)::before \{\s*content: none;\s*\}/);
  assert.match(rail, /\.rail>button\[aria-current\]\.dpb::before,\s*\.bd \.app\.r27>\.rail>button\[aria-current\]\.dpa::after \{\s*background: Highlight;\s*\}/);
});

test("the sidebar's + has no ring under a finger: its clear border is the page's own colour, and only there", () => {
  const { forced, rest } = sheet("shell/sidebar-reorder.css", /\.hh-e>\.add/);
  assert.equal(forced.length, 1);
  assert.match(forced[0], /\{\s*border-color: Canvas;\s*\}/);
  assert.doesNotMatch(rest, /\bCanvas\b/);
});

/** In the page: `__hc(el)` how it is painted, `__sys` the system's colours as this palette has them. */
const PROBE = `(() => {
  const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; };
  globalThis.__sys = Object.fromEntries(['Canvas', 'ButtonFace', 'ButtonText', 'ButtonBorder', 'Highlight', 'HighlightText', 'GrayText', 'Field', 'FieldText', 'CanvasText'].map((c) => [c, sys(c)]));
  globalThis.__hc = (e) => { if (!e) return null; const s = getComputedStyle(e), r = e.getBoundingClientRect(); return { bg: s.backgroundColor, ink: s.color, shadow: s.boxShadow, opacity: s.opacity, h: Math.round(r.height * 10) / 10, w: Math.round(r.width * 10) / 10, border: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].map(parseFloat), edge: s.borderTopColor }; };
  return globalThis.__sys;
})()`;
/** Whether a colour is a light one: the palette the system was asked for. */
const light = (c) => c.match(/[\d.]+/g).slice(0, 3).reduce((n, x) => n + Number(x), 0) > 382;
/** How the browser says a colour that is not drawn. */
const CLEAR = "rgba(0, 0, 0, 0)";
const HAIR = (colour) => `${colour} 0px 0px 0px 1px inset`;
const read = (app, sel) => app.run(`__hc([...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length))`);
/** `sel` pressed, then given the focus as a keyboard gives it, and read while it has it. */
const focused = (app, sel, press) =>
  app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); if (${!!press}) e.click(); e.focus({ focusVisible: true }); return { on: document.activeElement === e, ...__hc(e) }; })()`);
/** WCAG's contrast of two opaque colours, as the browser says them. */
const contrast = (a, b) => {
  const l = (c) => c.match(/[\d.]+/g).slice(0, 3).map((n) => n / 255).map((n) => (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)).reduce((t, n, i) => t + n * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [l(a), l(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
const paint = ({ bg, ink, shadow }) => ({ bg, ink, shadow });

/** New project's sheet, its name one of the kit's fields; a proposed project on its ask's page, its name and icon an ask's;
    Voice's two text areas, on a fill of their own: Cleanup's prompt, and the vocabulary's Or paste. */
const NAME = ".u-sheet.np-sh .u-input.np-name";
const AREA = ".us-page .u-set-voice textarea.u-set-area";
const newProject = ROUTES({}).find((r) => r.name === "new-project");
const HOME = { hash: "", ready: `!!document.querySelector('.col, .main')` };
const IMPORT = `[...document.querySelectorAll('.us-page .u-set-voice button')].find((b) => b.textContent.trim() === 'Import CSV')`;
/** Each page with a field or an icon: how it is reached, and on it each one's fill and ink of the system's. */
const FIELDS = [
  { ...HOME, press: () => newProject.open, fields: [[NAME, "Field", "FieldText"]] },
  { ...HOME, press: (ask) => `__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`, fields: [[".aki-ps-h input.aki-in", "Field", "FieldText"], [".aki-ps-h > .aki-icon", "ButtonFace", "ButtonText"]] },
  { hash: "#/settings/voice", ready: `!!document.querySelector(${J(AREA)})`, fields: [[AREA, "Field", "FieldText"]] },
  { hash: "#/settings/voice/vocabulary", ready: `!!${IMPORT}`, press: () => `${IMPORT}.click()`, fields: [[AREA, "Field", "FieldText"]] },
];
async function openFields(app, o, { hash, ready, press, fields }, ask) {
  await at(app, { ...o, hash, ready });
  if (press) await app.run(`(${press(ask)}, true)`);
  await app.until(fields.map(([sel]) => `!!document.querySelector(${J(sel)})`).join(" && "), 30_000);
  await app.run(`(document.activeElement?.blur(), true)`);
  await app.run(`new Promise((r) => setTimeout(() => r(true), 600))`);
  return app.run(PROBE);
}
/** The fields and the icon, normal then forced, in the palette of the app's mode and in the other (the app keeps its own
    mode whatever the system's): the same size, an edge only there, kept focused; dead and empty in grey. */
async function fieldsHold(app, o, ask, tag) {
  for (const page of FIELDS) {
    await openFields(app, { ...o, forced: false }, page, ask);
    const was = [];
    for (const [sel] of page.fields) {
      const e = await read(app, sel);
      assert.ok(e, `${tag}: ${sel} is drawn`);
      assert.equal(e.shadow, "none", `${tag}: ${sel} is flat without High Contrast`);
      was.push([e.w, e.h, ...e.border]);
    }
    for (const scheme of MODES) {
      const sys = await openFields(app, { ...o, scheme, forced: true }, page, ask);
      assert.deepEqual([light(sys.Field), light(sys.FieldText)], [scheme !== "ink", scheme === "ink"], `${tag}: the ${scheme} palette asked for`);
      for (const [i, [sel, bg, ink]] of page.fields.entries()) {
        const at = `${tag}, ${scheme} palette: ${page.hash} ${sel}`;
        const e = await read(app, sel);
        // In a sheet, its border (1px a side, but on a phone) is taken from what it holds: a field as wide as it is 2 less.
        const [w, ...rest] = was[i];
        assert.deepEqual([e.w, e.h, ...e.border], [sel === NAME && o.view !== "phone" ? w - 2 : w, ...rest], `${at} moves nothing`);
        const want = { bg: sys[bg], ink: sys[ink], shadow: HAIR(sys.ButtonBorder) };
        assert.deepEqual(paint(e), want, at);
        const f = await focused(app, sel, false);
        assert.deepEqual([f.on, paint(f)], [true, want], `${at} keeps it focused`);
        const [dead, hint] = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); const c = e.cloneNode(true); c.disabled = true; e.after(c); const d = __hc(c); c.remove(); const p = getComputedStyle(e, '::placeholder'); return [d, e.placeholder ? { ink: p.color, opacity: p.opacity } : null]; })()`);
        assert.deepEqual([dead.bg, dead.ink, dead.shadow, dead.opacity], [sys[bg], sys.GrayText, HAIR(sys.GrayText), "1"], `${at} disabled`);
        if (hint) assert.deepEqual(hint, { ink: sys.GrayText, opacity: "1" }, `${at}'s placeholder`);
      }
    }
  }
}

/** A count's page, a secret's ask and Fresh after's pill (put in the page as Lines.tsx draws it: a channel's own page needs
    a machine): each is one pill, its field bare in it. */
const WRAPPED = [
  [".us-page .us-step", ".us-step-n", () => ({ hash: "#/settings/general/snooze/hour", ready: `!!document.querySelector('.us-page .us-step > .us-step-n')` })],
  [".main.akv .um-secret-box", ".um-secret-in", (secret) => ({ hash: `#/inbox/${secret}`, ready: `!!document.querySelector('.main.akv[data-ask="${secret}"] .um-secret-in')` })],
  [".asx > .lnnum", ".u-input", () => ({ hash: "", ready: `!!document.querySelector('.col, .main')` })],
];
/** An ask for a secret, from a thread of its own: its value goes in one covered field. */
const seedSecret = (hub) => {
  const out = cmd(hub, "ask.raise", { title: "Add a token for the release", context: "The release pipeline needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name: "release-token", what: "A token to push the release with", service: "GitHub" }] }, madeId(cmd(hub, "thread.create", { title: "Release token" })));
  const id = askOf(out)?.id;
  if (!id) throw new Error(`the secret was not asked for: ${J(out).slice(0, 400)}`);
  return id;
};
/** Each wrapped field, normal then forced: the edge is the pill's alone, at rest, focused and dead; nothing moves. */
async function wrappedHold(app, o, secret, tag) {
  for (const [pill, inner, page] of WRAPPED) {
    const field = `${pill} ${inner}`;
    const open = async (forced) => {
      await at(app, { ...o, forced, ...page(secret) });
      if (pill.endsWith(".lnnum")) await app.run(`(() => { const d = document.createElement('div'); d.className = 'asx'; d.style.cssText = 'position:fixed;top:0;left:0;z-index:99'; d.innerHTML = '<span class="lnnum"><input class="u-input" type="number" placeholder="Never"></span>'; (document.querySelector('.bd') ?? document.body).append(d); return true; })()`);
      await app.run(`(document.activeElement?.blur(), true)`);
      return app.run(PROBE);
    };
    await open(false);
    const [was, bare] = [await read(app, pill), await read(app, field)];
    assert.ok(was && bare, `${tag}: ${pill} is drawn`);
    assert.deepEqual([was.shadow, bare.shadow], ["none", "none"], `${tag}: ${pill} is flat without High Contrast`);
    const sys = await open(true);
    const [now, own] = [await read(app, pill), await read(app, field)];
    assert.deepEqual([[now.w, now.h, ...now.border], [own.w, own.h, ...own.border]], [[was.w, was.h, ...was.border], [bare.w, bare.h, ...bare.border]], `${tag}: ${pill} moves nothing`);
    assert.deepEqual(paint(now), { bg: sys.Field, ink: sys.FieldText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: ${pill} is the field`);
    assert.deepEqual([own.shadow, own.bg, own.ink], ["none", CLEAR, sys.FieldText], `${tag}: ${field} draws no second edge`);
    for (const b of await app.run(`[...document.querySelectorAll(${J(`${pill} button:not(:disabled)`)})].filter((e) => e.getClientRects().length).map(__hc)`)) assert.equal(b.ink, sys.ButtonText, `${tag}: ${pill}'s presses are the system's`);
    const f = await focused(app, field, false);
    assert.deepEqual([f.on, f.shadow, paint(await read(app, pill))], [true, "none", paint(now)], `${tag}: ${pill} keeps it focused`);
    // Only a count can be dead: a secret's field is read-only while it is sent, and Fresh after's never is.
    if (inner !== ".us-step-n") continue;
    const dead = await app.run(`(() => { const p = [...document.querySelectorAll(${J(pill)})].find((e) => e.getClientRects().length), c = p.cloneNode(true); c.querySelector(${J(inner)}).disabled = true; p.after(c); const r = [__hc(c).shadow, __hc(c.querySelector(${J(inner)})).shadow]; c.remove(); return r; })()`);
    assert.deepEqual(dead, [HAIR(sys.GrayText), "none"], `${tag}: ${pill} disabled`);
  }
}

const SEG = ".us-page .hx-seg";
const ON = `${SEG} > button[aria-checked="true"]`;
const OFF = `${SEG} > button[aria-checked="false"]`;
const NAV = ".us-side-row";
const PLAIN = ".us-page .u-btn:not(.pri, .quiet, .danger, :disabled, [aria-disabled=true])";

/** A View on the kit in High Contrast: every way a choice says it is made and every button, at rest, pointed at and focused. */
async function viewHolds(app, o, tag) {
  await at(app, { ...o, ...VIEW });
  const { run, hold } = await openView(app, media(o));
  const sys = await run(PROBE);
  const all = await run(`({ on: matchMedia('(forced-colors: active)').matches, mode: document.documentElement.dataset.mode, page: ['--u-text', '--u-panel'].map((t) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:var(' + t + ')'; document.body.append(e); const c = getComputedStyle(e).color; e.remove(); return c; }), segs: [...document.querySelectorAll('.u-seg')].map((s) => [__hc(s), ...[...s.children].map(__hc)]), btns: [...document.querySelectorAll('.acts > .u-btn')].map(__hc) })`);
  assert.deepEqual([all.on, all.mode], [true, o.mode === "ink" ? "dark" : "light"], `${tag}: High Contrast on, in the app's mode`);
  // The palette is the system's, never the app's: what the app's own tones would leak shows as neither.
  assert.deepEqual([light(sys.ButtonText), light(sys.ButtonFace)], o.scheme === "ink" ? [true, false] : [false, true], `${tag}: the palette asked for`);
  for (const own of all.page) assert.ok(!Object.values(sys).includes(own), `${tag}: a tone of the app's (${own}) is told from the system's`);

  assert.equal(all.segs.length, 4);
  for (const [t, made, other] of all.segs) {
    assert.deepEqual([t.bg, t.edge, t.border], [sys.Canvas, sys.ButtonBorder, [1, 1, 1, 1]], `${tag}: the track`);
    assert.equal(t.h, o.finger ? 48 : 32, `${tag}: as high as without it`);
    assert.deepEqual([made.bg, made.ink, other.bg, other.ink], [sys.Highlight, sys.HighlightText, CLEAR, sys.ButtonText], `${tag}: the choice made and another`);
  }
  const shut = all.segs[0][3];
  assert.deepEqual([shut.bg, shut.ink], [CLEAR, sys.GrayText], `${tag}: a choice that cannot be made`);
  const [pri, plain, quiet, danger, soft, line, off1, off2] = all.btns.map((b) => [b.bg, b.ink, b.edge]);
  assert.deepEqual(pri, [sys.Highlight, sys.HighlightText, CLEAR], `${tag}: the primary`);
  for (const [name, b] of Object.entries({ plain, danger, soft, line })) assert.deepEqual(b, [sys.ButtonFace, sys.ButtonText, sys.ButtonBorder], `${tag}: ${name}`);
  assert.deepEqual(quiet, [CLEAR, sys.ButtonText, CLEAR], `${tag}: the quiet one`);
  for (const d of [off1, off2]) assert.deepEqual(d, [sys.ButtonFace, sys.GrayText, sys.GrayText], `${tag}: disabled`);

  // Under the pointer and in focus a choice keeps its own ink and fill, each way it is written.
  await run(`document.querySelector('[data-on="true"]').setAttribute('aria-disabled', 'true')`);
  const states = { hover: ["hover"], focus: ["focus", "focus-visible"] };
  for (const [sel, bg, ink] of [
    ['[aria-pressed="true"]', sys.Highlight, sys.HighlightText],
    ['[role="tab"][aria-selected="true"]', sys.Highlight, sys.HighlightText],
    ['[aria-pressed="false"]:not(:disabled)', CLEAR, sys.ButtonText],
    ['[role="tab"][aria-selected="false"]', CLEAR, sys.ButtonText],
    ['[aria-pressed="false"]:disabled', CLEAR, sys.GrayText],
    ['[data-on="true"][aria-disabled="true"]', sys.GrayText, sys.Canvas],
  ])
    for (const [state, forced] of Object.entries(states)) {
      await hold(`.u-seg > ${sel}`, forced);
      const e = await run(`__hc(document.querySelector(${J(`.u-seg > ${sel}`)}))`);
      assert.deepEqual([e.bg, e.ink], [bg, ink], `${tag}: ${sel} in ${state}`);
      await hold(`.u-seg > ${sel}`, []);
    }
  // A word a View sets inside a choice in the second colour or the fault's (Creative Matrix's states) takes the choice's ink.
  for (const [sel, ink] of [
    ['[aria-pressed="true"]', sys.HighlightText],
    ['[aria-pressed="false"]:not(:disabled)', sys.ButtonText],
    ['[aria-pressed="false"]:disabled', sys.GrayText],
    ['[data-on="true"][aria-disabled="true"]', sys.Canvas],
  ]) {
    const words = await run(`(() => { const e = document.querySelector(${J(`.u-seg > ${sel}`)}); return ['--u-text-2', '--u-fault'].map((t) => { const w = document.createElement('span'); w.style.color = 'var(' + t + ')'; w.textContent = 'word'; e.append(w); const c = getComputedStyle(w).color; w.remove(); return c; }); })()`);
    assert.deepEqual(words, [ink, ink], `${tag}: words inside ${sel}`);
  }
  // The quiet button has no fill to say it is pointed at or in focus: its edge does (which also shows the states held).
  for (const [state, forced] of Object.entries(states)) {
    await hold(".acts > .u-btn.quiet", forced);
    const e = await run(`__hc(document.querySelector('.acts > .u-btn.quiet'))`);
    assert.deepEqual([e.bg, e.ink, e.edge], [sys.ButtonFace, sys.ButtonText, sys.ButtonBorder], `${tag}: the quiet one in ${state}`);
    await hold(".acts > .u-btn.quiet", []);
  }
}

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast tells the choice, the page and the buttons apart, at rest and focused; without it nothing is drawn`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      seedView(app);
      const ids = v.finger ? null : seed(app);
      const ask = seedAsks(app.hub, app.world.projects[0]).accounting.id;
      const secret = seedSecret(app.hub);
      const sizes = {};
      for (const mode of MODES) {
        // The control first: no edge, no shadow; its sizes are High Contrast's too.
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          await at(app, { ...v, mode, forced, ...HARNESS });
          const sys = await app.run(PROBE);
          const [track, on, off, btn] = [await read(app, SEG), await read(app, ON), await read(app, OFF), await read(app, PLAIN)];
          assert.ok(track && on && off && btn, `${tag}: a choice and a button are drawn`);
          const nav = v.view === "phone" ? null : { on: await read(app, `${NAV}[aria-current="page"]`), off: await read(app, `${NAV}:not([aria-current])`) };
          // The Source choice is the kit's own: as far from its track across as down.
          assert.deepEqual(await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(SEG)})); return [s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft]; })()`), ["2px", "2px", "2px", "2px"], `${tag}: the track's padding`);
          const size = [track, on, off, btn, nav?.on, nav?.off].map((e) => e && [e.w, e.h, ...e.border]);
          if (!forced) {
            sizes[mode] = size;
            for (const e of [track, on, off, btn, nav?.on, nav?.off]) if (e) assert.equal(e.shadow, "none", `${tag}: flat`);
            assert.deepEqual(track.border, [0, 0, 0, 0], tag);
            continue;
          }
          assert.deepEqual(size, sizes[mode], `${tag}: nothing moves`);
          if (v.finger) assert.deepEqual([btn.h, btn.border[0]], [44, btn.border[2]], `${tag}: a finger's button is 44 with its clear edge`);
          if (v.finger) assert.ok(btn.border[0] > 0, `${tag}: the pill it paints is less than its box`);

          assert.deepEqual(paint(track), { bg: sys.Canvas, ink: track.ink, shadow: HAIR(sys.ButtonBorder) }, `${tag}: the track`);
          assert.deepEqual(paint(on), { bg: sys.Highlight, ink: sys.HighlightText, shadow: "none" }, `${tag}: the choice made`);
          assert.equal(off.ink, sys.ButtonText, `${tag}: another choice`);
          assert.notEqual(on.bg, off.bg);
          assert.notEqual(on.ink, off.ink);
          assert.deepEqual(paint(btn), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: a button`);
          if (nav) {
            assert.deepEqual([nav.on.bg, nav.on.ink], [sys.Highlight, sys.HighlightText], `${tag}: the page shown`);
            assert.notEqual(nav.on.bg, nav.off.bg);
            assert.notEqual(nav.on.ink, nav.off.ink);
            // Each row's mark is drawn in its row's own ink, never the app's.
            const mark = (row) => read(app, `${NAV}${row} > .us-side-ic:not(.pic)`);
            assert.deepEqual([(await mark(`[aria-current="page"]`)).ink, (await mark(":not([aria-current])")).ink], [sys.HighlightText, sys.ButtonText], `${tag}: the marks`);
          }
          const keeps = async (sel, rest, press) => {
            const f = await focused(app, sel, press);
            assert.equal(f.on, true, `${tag}: ${sel} has the focus`);
            assert.deepEqual(paint(f), paint(rest), `${tag}: ${sel} keeps it focused`);
          };
          await keeps(ON, on, true);
          await keeps(PLAIN, btn, false);

          // What cannot be pressed: the system's disabled ink, undimmed, on the button (either way it is said) and the choice.
          for (const how of ["disabled", "aria-disabled"]) {
            const d = await app.run(`(() => { const b = [...document.querySelectorAll(${J(PLAIN)})].find((e) => e.getClientRects().length); const c = b.cloneNode(true); c.setAttribute(${J(how)}, 'true'); b.after(c); const plain = __hc(c); c.classList.add('pri'); const pri = __hc(c); c.remove(); return { plain, pri }; })()`);
            for (const e of [d.plain, d.pri]) assert.deepEqual([e.bg, e.ink, e.shadow, e.opacity], [sys.ButtonFace, sys.GrayText, HAIR(sys.GrayText), "1"], `${tag}: ${how}`);
          }
          // The kit's own (`Seg` with `disabled`) says it by aria-disabled alone.
          for (const how of ["disabled", "aria-disabled"]) {
            const dead = await app.run(`(() => { const s = document.querySelector(${J(SEG)}).cloneNode(true); document.querySelector(${J(SEG)}).after(s); for (const b of s.querySelectorAll('button')) b.setAttribute(${J(how)}, 'true'); const r = [...s.querySelectorAll('button')].map((b) => [b.getAttribute('aria-checked') === 'true', __hc(b)]); s.remove(); return r; })()`);
            assert.deepEqual(dead.map(([made]) => made).sort(), [false, true], `${tag}: one made, one not`);
            for (const [made, e] of dead) assert.deepEqual([e.bg, e.ink], made ? [sys.GrayText, sys.Canvas] : [CLEAR, sys.GrayText], `${tag}: ${how}, a choice ${made ? "made" : "not made"}`);
          }

          // Last on this page: pressed, the page shown in Settings' list opens Models' own first page.
          if (nav) await keeps(`${NAV}[aria-current="page"]`, nav.on, true);

          // The setup sheet: its primary button beside its second one, and a choice with no older class beside it.
          await at(app, { ...v, mode, forced, ...SETUP });
          await app.run(PROBE);
          const lead = await read(app, ".us-page .u-btn.pri");
          assert.deepEqual([lead.bg, lead.ink], [sys.Highlight, sys.HighlightText], `${tag}: the primary button`);
          assert.notEqual(lead.bg, btn.bg);
          await openSetup(app);
          for (const b of await app.run(`[...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn:not(.quiet, :disabled, [aria-disabled=true])')].map((e) => [e.matches('.pri'), __hc(e)])`))
            assert.deepEqual(paint(b[1]), b[0] ? { bg: sys.Highlight, ink: sys.HighlightText, shadow: HAIR(CLEAR) } : { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: the sheet's foot`);
          assert.equal((await read(app, '.u-sheet .u-seg > button[aria-checked="true"]')).bg, sys.Highlight, `${tag}: the sheet's choice`);

          // A composer's chips: whole pills, the words on them the system's.
          await at(app, { ...v, mode, forced, ...COMPOSER });
          await openComposer(app);
          await app.run(PROBE);
          const chips = await app.run(`[...document.querySelectorAll('.comp .u-btn:is(.u-mp-chip, .u-mp-place):not(:disabled, [aria-disabled=true])')].filter((e) => e.getClientRects().length).map(__hc)`);
          assert.ok(chips.length, `${tag}: a chip is drawn`);
          for (const c of chips) assert.deepEqual(paint(c), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: a chip`);

          // The desktop's page numbers (a finger has none).
          if (ids) {
            const pages = ROUTES(ids).find((r) => r.name === "provider");
            await at(app, { ...v, mode, forced, hash: pages.hash, ready: `${pages.ready} && !!document.querySelector('.us-page .ppg .ppi[aria-current="page"]')` });
            await app.run(PROBE);
            const page = await read(app, '.us-page .ppg .ppi[aria-current="page"]');
            assert.deepEqual([page.bg, page.ink], [sys.Highlight, sys.HighlightText], `${tag}: the page number shown`);
          }

          await fieldsHold(app, { ...v, mode }, ask, tag);
          await wrappedHold(app, { ...v, mode }, secret, tag);

          // A View on the kit, High Contrast's palette as the app's mode and the other way round.
          for (const scheme of MODES) await viewHolds(app, { ...v, mode, scheme, forced }, `${tag}, a View in the ${scheme === "ink" ? "dark" : "light"} palette`);
        }
      }
    } finally {
      await app.close();
    }
  });

/** In the page: every field in sight, what draws its pill and the bare ones in one: which it is, how it is painted, whether a pill round it has a hairline too. */
const PILLS = `(() => {
  const PILL = '.u-search, .us-step, .lnnum, .um-secret-box, .u-input, .fld, .srch';
  const BARE = '.us-step-n, .um-secret-in, .lnnum > .u-input';
  const hair = (e, p) => { const s = getComputedStyle(e, p).boxShadow; return s === 'none' ? null : s; };
  return [...document.querySelectorAll(PILL)].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => {
    // A sheet's sticky search paints its fill, and its edge, on its ::after.
    const over = e.matches('.u-sheet-b > .u-search') ? '::after' : undefined;
    const s = getComputedStyle(e), typed = e.matches('input, textarea') ? e : e.querySelector('input, textarea');
    let up = false;
    for (let p = e.parentElement; p; p = p.parentElement) if (p.matches(PILL) && hair(p)) up = true;
    return { is: e.tagName.toLowerCase() + '.' + [...e.classList].join('.'), sheet: !!e.closest('.u-sheet-in'), kind: e.matches('.u-search') ? 'search' : e.matches('.fld, .srch') ? 'older' : e.matches('textarea') ? 'area' : e.matches('.u-input') ? 'input' : e.classList[0], bare: e.matches(BARE), off: !!typed?.disabled, hair: hair(e, over), own: over ? hair(e) : null, bg: getComputedStyle(e, over).backgroundColor, ink: typed ? getComputedStyle(typed).color : s.color, inner: typed && typed !== e ? [getComputedStyle(typed).backgroundColor, typed.matches('.us-step-n') ? null : hair(typed)] : null, up, borders: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].map(parseFloat), edge: s.borderTopColor, h: Math.round(e.getBoundingClientRect().height * 10) / 10, w: Math.round(e.getBoundingClientRect().width * 10) / 10 };
  });
})()`;
const SHEET = ".u-sheet-in";
/** In the page: the sheet, its grab and a word in it. */
const EDGE = `(() => { const e = [...document.querySelectorAll('${SHEET}')].filter((x) => x.getClientRects().length).at(-1), s = getComputedStyle(e), g = e.querySelector(':scope > .u-grab'); return { borders: ['Top', 'Right', 'Bottom', 'Left'].map((x) => parseFloat(s['border' + x + 'Width'])), edge: s.borderTopColor, adjust: s.forcedColorAdjust, inside: getComputedStyle(e.querySelector('h2')).forcedColorAdjust, grab: g && g.getClientRects().length ? getComputedStyle(g).backgroundColor : null, past: e.scrollWidth - e.clientWidth, box: [Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().height)] }; })()`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast shows where one is, each field's edge once and a sheet's edge; without it nothing is drawn`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const all = Object.fromEntries(Object.entries(scenes(seedScenes(app))).map(([k, f]) => [k, f(phone, v.finger)]));
      const seen = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          const to = async (scene) => (await atScene(app, { ...v, mode, forced }, scene), app.run(PROBE));

          // 1. Where one is: the open one and one that is not, at rest, then with the focus.
          const place = async (what, sel, other, { mark = false } = {}) => {
            const [on, off] = [await read(app, sel), other && (await read(app, other))];
            assert.ok(on && (off || !other), `${tag}: ${what}: the open one ${J(on)} and another ${J(off)}`);
            const sys = await app.run("__sys");
            if (!forced) return assert.notEqual(on.bg, sys.Highlight, `${tag}: ${what} has no system colour`);
            assert.deepEqual([on.bg, on.ink], [sys.Highlight, sys.HighlightText], `${tag}: ${what}`);
            if (off) assert.ok(off.bg !== on.bg && off.ink !== on.ink, `${tag}: ${what} is told from the others: ${J(off)}`);
            // All it says is in the selection's ink, or the selection's colour on a fill of that ink (a count).
            const inks = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); return [...e.querySelectorAll('*')].filter((x) => !x.closest('.sr, .u-sr, svg *') && x.getClientRects().length && (x.matches('svg') || [...x.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()))).map((x) => { let p = x, bg; do { bg = getComputedStyle(p).backgroundColor; p = p.parentElement; } while (bg === '${CLEAR}' && p); return [x.getAttribute('class') ?? x.tagName, getComputedStyle(x).color, bg]; }); })()`);
            for (const [cls, ink, bg] of inks) assert.ok((ink === sys.HighlightText && bg === sys.Highlight) || (ink === sys.Highlight && bg === sys.HighlightText), `${tag}: ${what}: ${cls} reads ${ink} on ${bg}`);
            if (mark) assert.equal(await app.run(`getComputedStyle([...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), '::before').content`), "none", `${tag}: ${what} has no bar beside it`);
            const f = await focused(app, sel, false);
            assert.equal(f.on, true, `${tag}: ${what} has the focus`);
            assert.deepEqual([f.bg, f.ink], [on.bg, on.ink], `${tag}: ${what} keeps it focused`);
          };
          /** What stands beside the open row, each drawn: its ink, its own fill (none), and no patch of the page's colour behind its words (an icon has none: every browser's own sheet says `preserve-parent-color` on it). */
          const beside = async (what, sel) => {
            const at = await app.run(`[...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => { const s = getComputedStyle(e); return [s.color, s.backgroundColor, e.matches('svg') ? 'none' : s.forcedColorAdjust]; })`);
            assert.ok(at.length, `${tag}: ${what} is drawn`);
            const sys = await app.run("__sys");
            for (const x of at) assert.deepEqual(x, [sys.HighlightText, CLEAR, "none"], `${tag}: ${what}`);
          };
          await to(all.nav);
          await place("Home's tile", ".rail > button.hmi[aria-current]", ".rail > button:not([aria-current])", { mark: true });
          if (phone) await place("the dock's tab", '.u-dock-b[aria-current="page"]', ".u-dock-b:not([aria-current], .u-dock-new)");
          else await place("the open View's row", '.col .row.vw-row[aria-current="page"]', ".col .row:not([aria-current])");
          await to(all.project);
          await place("a project's tile", ".rail > button[data-project][aria-current]", ".rail > button:not([aria-current])", { mark: true });
          if (!phone) {
            await place("the project's open row", ".col .row[aria-current]", ".col .row:not([aria-current])");
            const add = await read(app, ".col .hh-e > .add");
            assert.ok(add, `${tag}: a + is drawn`);
            if (v.finger) assert.deepEqual([add.w, add.h, add.border], [44, 44, [6, 4, 6, 8]], `${tag}: a finger's + is 44 with its clear edge`);
            if (v.finger) assert.equal(add.edge, forced ? (await app.run("__sys")).Canvas : CLEAR, `${tag}: no ring round the +`);

            // An open discussion: at rest its time, under a mouse its actions, swept and swiped.
            const ROW = `${OPEN_DISCUSSION} > .row`;
            await to(all.discussion);
            await place("the open discussion", ROW, ".col li.trw > .row:not([aria-current])");
            if (forced) {
              await app.run(`(document.activeElement?.blur(), true)`);
              const sys = await app.run("__sys");
              await beside("a discussion's time", `${OPEN_DISCUSSION} > .tr-at`);
              // A snoozed one's wake time stands where the time does: the same place, its own class.
              await app.run(`(() => { const t = document.querySelector(${J(`${OPEN_DISCUSSION} > .tr-at`)}); t.className = 'wk num'; return true; })()`);
              await beside("a discussion's wake time", `${OPEN_DISCUSSION} > .wk`);
              await app.run(`(() => { document.querySelector(${J(`${OPEN_DISCUSSION} > .wk`)}).className = 'tr-at num'; return true; })()`);
              const title = async (state) => assert.deepEqual(await app.run(`(() => { const r = document.querySelector(${J(ROW)}); return [getComputedStyle(r).backgroundColor, getComputedStyle(r.querySelector('.one')).color]; })()`), [sys.Highlight, sys.HighlightText], `${tag}: the open discussion's title, ${state}`);
              if (!v.finger) {
                const ACTS = `${OPEN_DISCUSSION} > .ra > .ib`;
                const acts = () => app.run(`[...document.querySelectorAll(${J(ACTS)})].filter((e) => e.getClientRects().length).map((e) => { const s = getComputedStyle(e); return [e.className, s.color, s.backgroundColor, getComputedStyle(e.querySelector('svg')).stroke]; })`);
                await hover(app, `${OPEN_DISCUSSION} .one`);
                await title("under a mouse");
                const rest = await acts();
                assert.ok(rest.length >= 2, `${tag}: its actions show under a mouse: ${J(rest)}`);
                for (const [cls, ...x] of rest) assert.deepEqual(x, [sys.HighlightText, CLEAR, sys.HighlightText], `${tag}: ${cls} at rest on the row`);
                const plate = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(`${OPEN_DISCUSSION} > .ra`)}), '::before'); return [s.backgroundColor, s.backgroundImage]; })()`);
                assert.deepEqual(plate, [sys.Canvas, `linear-gradient(${sys.Highlight}, ${sys.Highlight})`], `${tag}: they stand on the row's own tone, whole, never faded`);
                // Drawn at all, and down to the first line's foot (`--ra-foot`): 6 over a line of 20, a finger's 12.
                const drawn = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(`${OPEN_DISCUSSION} > .ra`)}), '::before'); return [s.content, s.height, matchMedia('(pointer: coarse)').matches]; })()`);
                assert.deepEqual(drawn.slice(0, 2), ['""', drawn[2] ? "32px" : "26px"], `${tag}: that tone is painted, as tall as the first line`);
                const tick = await hover(app, `${OPEN_DISCUSSION} > .ra > .stl`);
                const lit = (await acts()).filter(([, , bg]) => bg !== CLEAR);
                assert.deepEqual(lit.map(([, ...x]) => x), [[sys.Highlight, sys.HighlightText, sys.Highlight]], `${tag}: the one pointed at is turned round`);
                // Its tick drawn over the next row, held: both are swept. Escape lets go, and settles nothing.
                const [x, y] = [tick.x + tick.w / 2, tick.y + tick.h / 2];
                const to = await app.run(`(() => { const all = [...document.querySelectorAll('.col li.trw')].filter((e) => e.getClientRects().length), i = all.findIndex((e) => e.matches(${J(OPEN_DISCUSSION)})), r = (all[i + 1] ?? all[i - 1]).getBoundingClientRect(); return r.top + r.height / 2; })()`);
                await mouse(app, "mousePressed", x, y, 1);
                for (let i = 1; i <= 12; i++) (await mouse(app, "mouseMoved", x - 5 * i, y + ((to - y) * i) / 12, 1), await wait(16));
                await app.until(`!!document.querySelector('.col li.trw.swept > .row[aria-current]')`, 3_000);
                await wait(250);
                await title("swept");
                for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
                await mouse(app, "mouseReleased", x - 60, to, 0);
                await away(app);
              } else {
                await to(all.swiped);
                await title("swiped");
                // Its tray's pills, each a fill of its own (`::before`) under its glyph and word.
                const tray = await app.run(`[...document.querySelectorAll(${J(`${OPEN_DISCUSSION} > .ra .ib`)})].filter((e) => e.getClientRects().length).map((e) => [e.className, getComputedStyle(e).color, getComputedStyle(e, '::before').backgroundColor])`);
                assert.equal(tray.length, 2, `${tag}: More and Settle: ${J(tray)}`);
                for (const [cls, ink, bg] of tray) assert.ok(contrast(ink, bg) >= 7, `${tag}: ${cls} reads ${ink} on ${bg}`);
              }
            }
            // An open outcome: its rank and grip, "Later" on one put off, and Copy ID under a mouse.
            for (const [scene, li, marks] of [[all.outcome, "li.og:not(.og-later)", [".ogh", ".og-n", ".ogh > .ic"]], [all.later, "li.og-later", [".og-tag"]]]) {
              await to(scene);
              const OUT = `.col ${li}:has(> .row[aria-current])`;
              await place(`the open outcome (${scene.name})`, `${OUT} > .row`, ".col li.og > .row:not([aria-current])");
              if (!forced) continue;
              await app.run(`(document.activeElement?.blur(), true)`);
              for (const m of marks) await beside(`${scene.name}'s ${m}`, `${OUT} ${m}`);
              if (v.finger) continue;
              const sys = await app.run("__sys");
              await hover(app, `${OUT} .one`);
              for (const m of marks) await beside(`${scene.name}'s ${m} under a mouse`, `${OUT} ${m}`);
              const copy = await read(app, `${OUT} > .cpr`);
              // The selection's colour over the page's, so it is the row's own tone whatever `Highlight` lets through.
              assert.deepEqual([copy.ink, copy.bg, copy.opacity], [sys.HighlightText, sys.Canvas, "1"], `${tag}: ${scene.name}'s Copy ID`);
              assert.ok((await app.run(`getComputedStyle(document.querySelector(${J(`${OUT} > .cpr`)})).backgroundImage`)).includes(sys.Highlight), `${tag}: ${scene.name}'s Copy ID stands on the selection`);
              await away(app);
            }
            await to(all.card);
            await place("the Assistant's card", '.ia-card[aria-current="true"]');
          } else {
            // One message not read yet: the tab shown carries its count, a bare number as the other tabs' are.
            await to(all.card);
            await place("the dock's tab with a count", '.u-dock-b[aria-current="page"]', ".u-dock-b:not([aria-current], .u-dock-new)");
            const n = await read(app, '.u-dock-b[aria-current="page"] > .u-dock-n');
            assert.ok(n, `${tag}: its count is drawn`);
            if (forced) assert.equal(n.bg, CLEAR, `${tag}: its count has no chip`);
          }

          // 4. The Assistant's channel: the row open in its list, its filled buttons, its links on and Fresh after.
          await to(all.assistant);
          const sys = await app.run("__sys");
          // Beside the page on the desktop alone: narrower, the page stands by itself.
          if (v.view === "desktop") await place("the Assistant's channel row", ".asx .chrow[aria-current]", ".asx .chrow:not([aria-current])");
          const FILLED = ".asx .lnv > .u-btn.quiet:not(.lnlink)";
          const filled = await read(app, FILLED);
          const link = await read(app, ".asx .lnv > .u-btn.lnlink");
          assert.equal(filled.shadow, forced ? HAIR(sys.ButtonBorder) : "none", `${tag}: a filled quiet button`);
          assert.ok(link, `${tag}: a link on is drawn`);
          assert.equal(link.shadow, "none", `${tag}: a link on`);
          // Its switches, one on and one off: filled and hollow, the knob in the ink that stands on each.
          const switches = await app.run(`Object.fromEntries(['true', 'false'].map((on) => { const e = document.querySelector('.asx .lnr .u-switch[aria-checked="' + on + '"]'); if (!e) return [on, null]; const s = getComputedStyle(e); return [on, { bg: s.backgroundColor, hollow: s.backgroundImage !== 'none', knob: getComputedStyle(e.querySelector('i')).backgroundColor }]; }))`);
          assert.ok(switches.true && switches.false, `${tag}: a switch on and one off are drawn: ${J(switches)}`);
          if (forced) assert.deepEqual(switches, { true: { bg: sys.Highlight, hollow: false, knob: sys.HighlightText }, false: { bg: sys.ButtonText, hollow: true, knob: sys.ButtonText } }, `${tag}: the switches`);
          if (forced) {
            assert.deepEqual([filled.bg, filled.ink], [sys.ButtonFace, sys.ButtonText], `${tag}: a filled quiet button`);
            assert.deepEqual(paint(await focused(app, FILLED, false)), paint(filled), `${tag}: it keeps it focused`);
            const off = await app.run(`(() => { const b = document.querySelector(${J(FILLED)}), c = b.cloneNode(true); c.disabled = true; b.after(c); const r = __hc(c); c.remove(); return r; })()`);
            assert.deepEqual([off.ink, off.shadow, off.opacity], [sys.GrayText, HAIR(sys.GrayText), "1"], `${tag}: disabled`);
          }

          // 2. The fields, wherever one is drawn: an edge on the pill, once, hugging what a finger's 36-in-44 paints.
          const kinds = new Set();
          const sweep = async (where) => {
            const now = await app.run(PILLS);
            assert.ok(now.length, `${tag}: ${where} has a field`);
            const key = `${where} ${mode}`;
            // A sheet's border, 1px a side but on a phone, is taken from what it holds: a field as wide as the sheet is 2 less.
            const size = now.map((e) => [e.is, forced && !phone && e.sheet && seen[key]?.some(([is, w]) => is === e.is && w === e.w + 2) ? e.w + 2 : e.w, e.h, ...e.borders]);
            if (!forced) seen[key] = size;
            else assert.deepEqual(size, seen[key], `${tag}: ${where}: nothing moves`);
            holds(now, where);
            return now;
          };
          const holds = (now, where) => {
            for (const e of now) {
              kinds.add(e.kind);
              const what = `${tag}: ${where}: ${e.is}`;
              if (!forced) {
                assert.deepEqual([e.hair, e.own], [null, null], `${what} is flat`);
                continue;
              }
              if (e.bare) assert.equal(e.hair, null, `${what} is bare`);
              else assert.deepEqual([e.hair, e.bg, e.up, e.own], [HAIR(e.off ? sys.GrayText : sys.ButtonBorder), sys.Field, false, null], `${what}: one edge`);
              if (e.inner) assert.deepEqual(e.inner, [CLEAR, null], `${what}: the field in it is bare`);
              assert.equal(e.ink, e.off ? sys.GrayText : sys.FieldText, `${what}: its words`);
              if (e.borders[0]) assert.equal(e.edge, CLEAR, `${what}: its clear border is not drawn`);
            }
          };
          /** Every field in sight disabled, and read again: the system's disabled ink, on its words and on its edge. */
          const dead = async (where, kindsOff) => {
            if (!forced) return;
            await app.run(`(() => { for (const e of document.querySelectorAll(':is(.us-page, .u-sheet) :is(.u-input, .fld input, .srch input)')) e.disabled = true; return true; })()`);
            const off = (await app.run(PILLS)).filter((e) => e.off && e.kind !== "search");
            for (const k of kindsOff) assert.ok(off.some((e) => e.kind === k && !e.bare), `${tag}: ${where}: a disabled ${k} was read`);
            holds(off, `${where}, disabled`);
          };
          await sweep("the channel");
          assert.ok(kinds.has("lnnum"), `${tag}: Fresh after`);

          // 3. A sheet: its edge, as it opens and with the focus on itself, on nothing it holds.
          const edge = async (where) => {
            const key = `${where} edge ${mode}`;
            const e = await app.run(EDGE);
            if (!forced) {
              seen[key] = e.box;
              return assert.deepEqual(e.borders, [0, 0, 0, 0], `${tag}: ${where}: no border`);
            }
            const want = { borders: phone ? [1, 0, 0, 0] : [1, 1, 1, 1], edge: sys.CanvasText, adjust: "auto", inside: "auto", grab: phone ? sys.CanvasText : null, past: 0 };
            const { box, ...is } = e;
            assert.deepEqual(is, want, `${tag}: ${where}`);
            assert.equal(box[0], seen[key][0], `${tag}: ${where}: as wide as without it`);
            const on = await app.run(`(() => { const e = [...document.querySelectorAll('${SHEET}')].filter((x) => x.getClientRects().length).at(-1); if (!e.hasAttribute('tabindex')) e.tabIndex = -1; e.focus({ focusVisible: true }); return document.activeElement === e; })()`);
            assert.equal(on, true, `${tag}: ${where} has the focus`);
            const { box: _, ...held } = await app.run(EDGE);
            assert.deepEqual(held, want, `${tag}: ${where} keeps it focused`);
          };
          if (v.view === "desktop") {
            await to(all.people);
            await place("the Approved list's row", ".asx .ait[aria-current]", ".asx .ait:not([aria-current])");
            const pic = await read(app, ".asx .ait[aria-current] > .apic");
            assert.ok(pic, `${tag}: its picture is drawn`);
            if (forced) assert.equal(pic.bg, CLEAR, `${tag}: its picture has no disc of its own`);
          }
          for (const scene of [all.search, all.provider, all.list, all.role, all.secret]) {
            await to(scene);
            const now = await sweep(scene.name);
            if (v.finger && scene === all.search) assert.deepEqual([now[0].h, now[0].borders[0]], [44, 4], `${tag}: a finger's search is 44 with its clear edge`);
            if (/-sheet$/.test(scene.name)) await edge(scene.name);
            if (scene === all.provider) await dead(scene.name, ["older", "us-step"]);
            if (scene === all.role) await dead(scene.name, ["input", "area"]);
          }
          assert.deepEqual(["search", "older", "us-step", "input", "area", "um-secret-box"].filter((k) => !kinds.has(k)), [], `${tag}: every kind of field was read`);
          await at(app, { ...v, mode, forced, ...SETUP });
          await openSetup(app);
          await app.run(PROBE);
          await edge("setup");
        }
    } finally {
      await app.close();
    }
  });
