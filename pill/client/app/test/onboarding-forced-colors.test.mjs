// The setup guide in Windows' High Contrast (`forced-colors: active`), which paints every fill one colour: a choice made,
// the step shown, how far along the guide is and the edge of a button, a chip or a field were lost
// (itm_01MAHZYGQ4GG15WCJYGVW7K3NA). There each control takes the system's own colours, as the kit's do
// (high-contrast-forced-colors.test.mjs); what holds others keeps the browser's and takes a frame. Never by an outline
// (no-focus-outline.css takes those off whatever has the focus), never outside the media query, nothing moved. Read from
// the stylesheet, then (CHROME set) from the running app: every control of every scene, at rest, focused and pointed at, with
// the app's mode the system's and against it (Pill starts Dark whatever the system's: a tone of its own left under the
// system's ink then reads as nothing, and one that matches it hides). With them the app's own parts the guide shows: the kit's
// switch, on and off, one that cannot be turned too, and Tailscale's setup (places.css), here and in Places' Connection. And
// two things in the guide's own colours: Send keeps its arrow under a mouse, and a phone's Menu dims the page, never hides it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { MODES, VIEWS } from "./high-contrast-forced-colors-shots.mjs";
import { CONNECTION, SCENES, clear, openFlow, openGuide, openPage, openScene, repaint, SETTLE, still } from "./onboarding-forced-colors-shots.mjs";

const J = JSON.stringify;
const live = !!process.env.CHROME;
const sheet = (name) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src", name), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const css = sheet("onboarding/onboarding.css");
const BLOCK = /@media \(forced-colors: active\) \{[\s\S]*?\n\}/g;
const forced = (css.match(BLOCK) ?? []).join("\n");

/** Split at the commas outside brackets. */
function split(list) {
  const out = [""];
  let depth = 0;
  for (const ch of list) {
    if (ch === "(" || ch === "[") depth++;
    if (ch === ")" || ch === "]") depth--;
    if (ch === "," && !depth) out.push("");
    else out[out.length - 1] += ch;
  }
  return out.map((s) => s.trim());
}
/** Every plain selector a list stands for, its `:is(…)` written out. */
function expand(list) {
  return split(list).flatMap((sel) => {
    const from = sel.indexOf(":is(");
    if (from < 0) return [sel];
    let to = from + 4;
    for (let depth = 1; depth; to++) depth += sel[to] === "(" ? 1 : sel[to] === ")" ? -1 : 0;
    return split(sel.slice(from + 4, to - 1)).flatMap((one) => expand(sel.slice(0, from) + one + sel.slice(to)));
  });
}
const RULES = [...forced.matchAll(/(?<=[{}])\s*([^{}@]+)\{([^{}]*)\}/g)].map((m) => ({ on: expand(m[1].trim()), body: m[2] }));

test("under forced colors the guide names the system's colours alone, and only there; no outline", () => {
  assert.equal(css.match(BLOCK)?.length, 1);
  assert.ok(RULES.length > 20, `${RULES.length} rules read`);
  assert.doesNotMatch(forced, /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|color-mix)\(/i);
  assert.doesNotMatch(forced, /outline/);
  assert.doesNotMatch(css.replace(BLOCK, ""), /forced-color|\b(?:Canvas|CanvasText|ButtonFace|ButtonText|ButtonBorder|Highlight|HighlightText|GrayText|Field|FieldText)\b/);
});

test("only a control opts out of the forced colors, never what holds others", () => {
  const LEAF = /^(?:(?:button)?\.onb-(?:btn|ib|chip|seg|st|in|mr|rl)\b|button:hover$|\.btn\b|\.chip\b|select\b|\.sel-v\b|i\b|\[data-slot="segmented-control-item"\]|\[aria-current="true"\])/;
  const out = RULES.filter((r) => /forced-color-adjust:none/.test(r.body)).flatMap((r) => r.on);
  assert.ok(out.length > 12, `${out.length} opt out`);
  for (const sel of out) assert.match(sel.split(/[\s>]+/).at(-1), LEAF, sel);
  assert.doesNotMatch(forced, /forced-color-adjust:(?!none)/);
});

test("a frame's 1px comes out of its own padding, and no control changes its size", () => {
  const framed = RULES.filter((r) => /(?:^|;)border:/.test(r.body));
  assert.ok(framed.length >= 11);
  for (const r of framed) assert.match(r.body, /padding:|position:absolute;inset:0/, r.on.join());
  // Padding alone only where it shrinks what is painted inside a box that stands (`content-box`): the live test holds the box.
  const clipped = RULES.filter((r) => /background-clip:content-box/.test(r.body));
  assert.deepEqual(clipped.flatMap((r) => r.on), ['.onb .onb-mini .onb-rl[aria-current="true"]']);
  for (const r of clipped) assert.doesNotMatch(r.body, /(?:^|;)(?:(?:min-|max-)?(?:width|height)|margin|font|gap)[\w-]*:/);
  for (const r of RULES.filter((x) => !framed.includes(x) && !clipped.includes(x))) assert.doesNotMatch(r.body, /(?:^|;)(?:(?:min-|max-)?(?:width|height)|padding|margin|font|gap)[\w-]*:/, r.on.join());
});

test("Tailscale's setup and its command take a frame out of their own padding, and none in a Connection card", () => {
  const places = sheet("design/places.css");
  const rule = (text, sel) => [...text.matchAll(/(?<=[{}]|^)\s*([^{}@]+)\{([^{}]*)\}/g)].filter((m) => m[1].trim() === sel).map((m) => m[2]);
  const block = places.match(/@media \(forced-colors:active\)\{[\s\S]*?\n\}/g)?.filter((b) => /\.ptsu/.test(b)) ?? [];
  assert.equal(block.length, 1);
  assert.deepEqual(rule(block[0], ":is(.pdr,.plc) .ptsu"), ["border:1px solid CanvasText;padding:11px 13px"]);
  assert.deepEqual(rule(block[0], ":is(.pdr,.plc2) .pcn .ptsu"), ["border:0;padding:0"]);
  assert.deepEqual(rule(block[0], ":is(.pdr,.plc) .ptsu .pcm"), ["border:1px solid CanvasText;padding:7px 5px 7px 13px"]);
  assert.doesNotMatch(block[0], /forced-color-adjust|outline|#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|color-mix)\(/i);
  // What the frames are taken out of.
  const own = places.replace(block[0], "");
  assert.match(rule(own, ":is(.pdr,.plc) .ptsu").join(), /(?:^|;)padding:12px 14px;/);
  assert.match(rule(own, ":is(.pdr,.plc) .pcm").join(), /(?:^|;)padding:8px 6px 8px 14px;/);
});

test("in the guide's own colours Send is left out of the other icon buttons' hover, and the phone's Menu lies on the kit's scrim", () => {
  const own = css.replace(BLOCK, "");
  const hovers = [...own.matchAll(/([^{}]*\.onb-(?:ib|snd)[^{}]*:hover[^{}]*)\{/g)].map((m) => m[1].trim());
  assert.deepEqual(hovers, ['.onb button.onb-ib:not(.onb-snd,:disabled,[aria-disabled="true"]):hover']);
  assert.match(own, /\.onb \.onb-sheet\{[^}]*;background:var\(--u-scrim,/);
});

const CLEAR = "rgba(0, 0, 0, 0)";
const HAIR = (colour) => `${colour} 0px 0px 0px 1px inset`;
/** A field's line while it has the focus (no-focus-outline.css): its own, thicker and the selection's. */
const LINE = (colour) => `${colour} 0px 0px 0px 2px inset`;
const OFF = `:is(:disabled, [aria-disabled="true"], [data-disabled])`;
const ITEM = `[data-slot="segmented-control-item"]`;
/** What each control is held to (its switch is the kit's, `.u-switch`: u-switch-tone-step.test.mjs), the first it matches: [its selector in `.onb`, fill, ink, edge]. */
const HELD = (s) => {
  const face = [s.ButtonFace, s.ButtonText, HAIR(s.ButtonBorder)], made = [s.Highlight, s.HighlightText, "none"], bare = [CLEAR, s.ButtonText, "none"], dead = [s.ButtonFace, s.GrayText, HAIR(s.GrayText)], gone = [CLEAR, s.GrayText, "none"];
  return [
    [`.onb-btn.q${OFF}`, ...gone],
    [`.onb-btn${OFF}`, ...dead],
    [".onb-btn.pri", ...made],
    [".onb-btn.q", ...bare],
    [".onb-btn", ...face],
    [`.onb-cpr .onb-snd${OFF}`, ...dead],
    [".onb-cpr .onb-snd", ...made],
    [`.onb-cpr .onb-ib${OFF}`, ...gone],
    [":is(.onb-menu-b, .onb-sheet-h .onb-ib, .onb-sbh .onb-ib, .onb-cpr .onb-ib)", ...bare],
    [`.onb-ib${OFF}`, ...dead],
    [".onb-ib", ...face],
    [`.onb-chip${OFF}`, ...gone],
    ['.onb-chip[aria-pressed="true"]', ...made],
    [".onb-chip", ...face],
    [".onb-seg", s.Canvas, null, HAIR(s.ButtonBorder)],
    [`:is(.onb-seg, .onb-opts) > ${ITEM}[aria-checked="true"]${OFF}`, s.GrayText, s.Canvas, "none"],
    [`:is(.onb-seg, .onb-opts) > ${ITEM}${OFF}`, ...gone],
    [`.onb-seg > ${ITEM}[aria-checked="true"]`, ...made],
    [`.onb-seg > ${ITEM}`, ...bare],
    [`.onb-opts > ${ITEM}[aria-checked="true"]`, ...made],
    [`.onb-opts > ${ITEM}`, ...bare],
    ['.onb-st[aria-current="step"]', ...made],
    [".onb-st", ...bare],
    [`.onb-in${OFF}`, s.Field, s.GrayText, HAIR(s.GrayText)],
    [".onb-in", s.Field, s.FieldText, HAIR(s.ButtonBorder)],
    [".onb-lanes > i.c", s.Highlight, null, `${s.Highlight} 0px 0px 0px 1px`],
    [":is(.onb-lanes > i.d, .onb-who .trk > i.k)", s.CanvasText, null, HAIR(s.CanvasText)],
    [":is(.onb-lanes, .onb-who .trk) > i", CLEAR, null, HAIR(s.CanvasText)],
    ['.onb-mini :is(.onb-mr[aria-current="page"], .onb-rl[aria-current="true"], .onb-dock [aria-current="true"])', ...made],
    [`.onb-hx .btn.pri.dng${OFF}`, ...dead],
    [".onb-hx .btn.pri.dng", ...made],
    [`.onb-pairw .ppab .btn.ton${OFF}`, ...dead],
    [".onb-pairw .ppab .btn.ton", ...face],
    [`:is(.onb-hx, .onb-pairw) .btn${OFF}`, ...dead],
    [":is(.onb-hx, .onb-pairw) .btn.pri", ...made],
    [":is(.onb-hx, .onb-pairw) .btn", ...face],
    ['.onb-hx .pks .chip[aria-pressed="true"]', ...made],
    [".onb-hx .pks .chip", ...face],
    [`.onb-hx .sel.hx-sel > select${OFF}`, s.Field, s.GrayText, HAIR(s.GrayText)],
    [".onb-hx .sel.hx-sel > select", s.Field, s.FieldText, HAIR(s.ButtonBorder)],
    [`.onb-hx .stf .sel > select${OFF}`, s.Field, s.GrayText, HAIR(s.GrayText)],
    [".onb-hx .stf .sel > select", s.Field, s.FieldText, HAIR(s.ButtonBorder)],
    [`.onb-hx .sel > select${OFF} ~ .sel-v`, CLEAR, s.GrayText, "none"],
    [".onb-hx .sel > .sel-v", CLEAR, s.FieldText, "none"],
  ];
};
/** What holds others: its own frame (top, right, bottom, left), the browser's colours for it and all inside. */
const ALL = "1px 1px 1px 1px";
const FRAMES = [
  ...[".onb-hr.open", ".onb-pairw", ".onb-ck .sub.onb-hx", ".onb-relay", ".onb-prompt", ".onb-pairw .ppa", ".onb-pairw .pplk .pcm", ".ptsu .pcm", ".onb-cp", ".onb-ask:not(.done)", ".onb-menu", ".onb-msg.me"].map((sel) => [sel, ALL]),
  [".onb-sheet-in", "1px 1px 0px 1px"],
  [".onb-solo .onb-phone", "6px 6px 6px 6px"],
];
/** The app's own controls in the guide's panels, and the miniature's that answer a mouse: pointed at where they stand. */
const POINTED = /\.btn|\.pks|select|\.onb-snd/;

/** Every state a control has, most of which no scene is in, set down in the step's own pane. */
const item = (attrs) => `<button type="button" role="radio" data-slot="segmented-control-item" ${attrs}><svg class="onb-ic s"></svg><span>Choice</span><small>Why</small></button>`;
const items = ['aria-checked="true"', 'aria-checked="false"', 'aria-checked="false" aria-disabled="true"', 'aria-checked="true" aria-disabled="true"', 'aria-checked="false" data-disabled', 'aria-checked="true" disabled'].map(item).join("");
const each = (tag, cls, states) => states.map((a) => `<${tag} type="${tag === "input" ? "text" : "button"}" class="${cls}" ${a}>${tag === "input" ? "" : "<span>Word</span></button>"}`).join("");
const SHUT = ["", "disabled", 'aria-disabled="true"'];
const STATES = `<div id="hc-states" style="display:grid;gap:8px;justify-items:start">${[
  ...["onb-btn", "onb-btn pri", "onb-btn q", "onb-btn sm", "onb-ib"].map((c) => each("button", c, SHUT)),
  each("button", "onb-chip", [...SHUT, 'aria-pressed="true"', 'aria-pressed="false"']),
  `<div class="onb-seg">${items}</div>`, `<div class="onb-opts">${items}</div>`, `<div class="onb-opts two">${items}</div>`,
  each("button", "onb-st", ["", 'aria-current="step"']),
  each("input", "onb-in", ['placeholder="Name"', "disabled"]),
  `<div class="onb-lanes"><i class="d"></i><i class="c"></i><i></i></div>`,
  `<div class="onb-cpr">${SHUT.map((a) => `<button type="button" class="onb-ib onb-snd" ${a}><svg class="onb-ic s"></svg></button>`).join("")}${each("button", "onb-ib", SHUT)}</div>`,
  // The kit's switch by itself (laid out, as a screen lays it: on a line of words its padding would move the line), and in
  // its Toggle's row, where a finger's track is its ::after.
  ...[(b) => `<div style="display:flex">${b}</div>`, (b) => `<div class="u-toggle"><span class="u-toggle-t">Word</span>${b}</div>`].map((row) => ["false", "true"].flatMap((on) => SHUT.map((a) => row(`<button type="button" role="switch" class="u-switch" aria-checked="${on}" ${a}><i></i></button>`))).join("")),
].map((x) => `<div>${x}</div>`).join("")}</div>`;

const PROBE = `(() => {
  const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; };
  // As it is seen: dimmed by whatever holds it too.
  const seen = (e) => { let o = 1; for (let x = e; x && !x.matches('.onbw'); x = x.parentElement) o *= Number(getComputedStyle(x).opacity); return String(o); };
  // A line drawn clear is none.
  const paint = (e) => { const s = getComputedStyle(e); return { bg: s.backgroundColor, ink: s.color, shadow: /^rgba\\(0, 0, 0, 0\\) [^,]*$/.test(s.boxShadow) ? 'none' : s.boxShadow, opacity: seen(e), focused: e.matches(':focus-visible') }; };
  const shown = (e) => e.checkVisibility() && e.getBoundingClientRect().width > 0;
  globalThis.__g = {
    paint,
    all: (sel) => [...document.querySelectorAll('.onb :is(' + sel + ')')].filter(shown),
    /** Every control in the guide: which of \`kinds\` it is, how it is painted, and the ink of the words in it. */
    read: (kinds) => {
      const out = [];
      const known = new Set();
      kinds.forEach((sel, kind) => { for (const e of globalThis.__g.all(sel)) { if (known.has(e)) continue; known.add(e); out.push({ kind, say: e.outerHTML.slice(0, 140), ...paint(e), words: [...new Set([...e.querySelectorAll(':not(svg *, select *)')].map((x) => getComputedStyle(x).color))], options: [...new Set([...e.querySelectorAll('option, optgroup')].map((x) => getComputedStyle(x).backgroundColor + ' / ' + getComputedStyle(x).color))], chevron: e.matches('select') ? getComputedStyle(e.parentElement.querySelector(':scope > .ic')).color : null }); } });
      return out;
    },
    /** Each control of \`kinds\` met, the first of its kind, focused as a keyboard focuses it, and read again. */
    focused: async (kinds, met) => {
      const out = [];
      for (const kind of met) {
        const e = globalThis.__g.first(kinds, kind);
        e.focus({ focusVisible: true, preventScroll: true });
        if (document.activeElement !== e) continue;
        await globalThis.__g.rest();
        out.push({ kind, say: e.outerHTML.slice(0, 140), ...paint(document.activeElement), words: [] });
      }
      return out;
    },
    /** The first control of a kind that is of none before it. */
    first: (kinds, kind) => globalThis.__g.all(kinds[kind]).find((x) => !kinds.slice(0, kind).some((s) => x.matches('.onb :is(' + s + ')'))),
    /** A frame drawn, and every fade it started at its end. */
    rest: async () => { await new Promise((r) => requestAnimationFrame(r)); for (const a of document.getAnimations()) if (Number.isFinite(a.effect?.getComputedTiming().endTime) && !a.effect.target?.closest?.('.onb-desk')) a.finish(); },
    /** Every switch in \`within\`: its track, on whichever part draws it, how large that stands, and its knob. */
    switches: async (within, focus) => {
      const out = [];
      for (const e of [...document.querySelectorAll(within + ' .u-switch')].filter(shown)) {
        if (focus) { e.focus({ focusVisible: true, preventScroll: true }); if (document.activeElement !== e) continue; await globalThis.__g.rest(); }
        out.push(globalThis.__g.switchOf(e));
      }
      return out;
    },
    switchOf: (e) => {
      const after = getComputedStyle(e, '::after');
      const part = after.content === 'none' ? getComputedStyle(e) : after;
      const px = (n) => parseFloat(part[n]) || 0;
      const size = (side, a, b) => px(side) + (part.boxSizing === 'border-box' ? 0 : px(a) + px(b));
      return {
        say: e.outerHTML.slice(0, 140), after: part === after, on: e.getAttribute('aria-checked') === 'true', off: e.matches(':disabled, [aria-disabled="true"]'),
        track: part.backgroundColor, fill: part.backgroundImage.replace(/\\s+/g, ' '), clip: part.backgroundClip, pad: part.padding,
        knob: getComputedStyle(e.querySelector('i')).backgroundColor, opacity: seen(e), size: [size('width', 'paddingLeft', 'paddingRight'), size('height', 'paddingTop', 'paddingBottom')],
      };
    },
    /** A colour as \`color\` says it: [red, green, blue, alpha], whichever way the browser writes it. */
    rgba: (c) => { const n = c.match(/[\\d.]+(?:e-?\\d+)?/g).map(Number); const by = c.startsWith('color(') ? 255 : 1; return [...n.slice(0, 3).map((x) => Math.round(x * by)), n[3] ?? 1]; },
    /** What opts out of the forced colors, options too, and every icon, painted in a colour that is not one of \`sys\`. */
    strays: (sys) => {
      const ours = new Set([...sys, 'rgba(0, 0, 0, 0)']);
      const say = (e, what) => what + ' ' + (e.closest('button, select, .sel, li, div') ?? e).className + ' > ' + e.outerHTML.slice(0, 120);
      const own = [...document.querySelectorAll('.onb *')].filter((e) => !e.closest('.onb-desk, .wmk, .pqr, .u-switch') && !e.parentElement.closest('svg'));
      const out = [];
      let read = 0;
      for (const e of own) {
        const s = getComputedStyle(e);
        if (e.matches('svg')) { if (!shown(e)) continue; read++; if (!ours.has(s.color)) out.push(say(e, 'icon ' + s.color)); continue; }
        if (s.forcedColorAdjust !== 'none' || !(e.matches('option, optgroup') || shown(e))) continue;
        read++;
        if (!ours.has(s.backgroundColor)) out.push(say(e, 'fill ' + s.backgroundColor));
        if (!ours.has(s.color)) out.push(say(e, 'ink ' + s.color));
        for (const c of s.boxShadow.match(/(?:rgba?|color|oklab|oklch)\\([^)]*\\)/g) ?? []) if (!ours.has(c)) out.push(say(e, 'edge ' + c));
      }
      return { read, out };
    },
    /** Which of the lockup's two drawings shows. */
    lockup: () => [...document.querySelectorAll('.onb .onb-logo .wmk > svg')].map(shown),
    /** Where everything in the guide stands, but the pals (alive) and what is inside a picture. */
    boxes: () => [...document.querySelectorAll('.onb *')].filter((e) => !e.closest('.onb-desk') && !e.parentElement.closest('svg') && shown(e)).map((e) => { const r = e.getBoundingClientRect(); return [e.tagName + '.' + (e.getAttribute('class') ?? ''), e.textContent, ...[r.left, r.top + document.querySelector('.onbw').scrollTop, r.width, r.height].map((n) => Math.round(n * 10) / 10)]; }),
  };
  return Object.fromEntries(['Canvas', 'CanvasText', 'ButtonFace', 'ButtonText', 'ButtonBorder', 'Highlight', 'HighlightText', 'GrayText', 'Field', 'FieldText', 'LinkText'].map((c) => [c, sys(c)]));
})()`;
/** A switch as the system's colours say it: hollow while off, filled while on, in the disabled ink while it cannot be turned. */
function holdSwitch(e, sys, say) {
  const ink = e.off ? sys.GrayText : e.on ? sys.Highlight : sys.ButtonText;
  const hollow = `linear-gradient(${sys.ButtonFace}, ${sys.ButtonFace}), none`;
  const knob = e.on ? (e.off ? sys.Canvas : sys.HighlightText) : ink;
  assert.deepEqual([e.track, e.fill, e.knob, e.opacity, e.pad], [ink, e.on ? "none" : hollow, knob, "1", "1px"], `${say}: ${e.say}`);
  // The hollow leaves the edge clear: the gradient stops at the padding, the ink under it does not.
  if (!e.on) assert.equal(e.clip, "content-box, border-box", `${say}: ${e.say}`);
  assert.notEqual(e.knob, e.on ? e.track : sys.ButtonFace, `${say}: its knob is seen: ${e.say}`);
}
/** Which of the eight a switch is: on or off, turned or not, its track its own or its Toggle's. */
const stateOf = (e) => `${e.on ? "on" : "off"}${e.off ? " disabled" : ""}${e.after ? " after" : ""}`;

/** What each view must have met besides the controls and the frames: every state of a switch, and Send under a mouse. */
const MET = (v) => [...["on", "off", "on disabled", "off disabled"].flatMap((s) => (v.finger ? [s, `${s} after`] : [s])), ...(v.finger ? [] : ["Send, pointed at", "Send off, pointed at"])];
/** How each scene is painted: in the guide's own colours, then forced, the system's palette the app's mode and against it. */
const PASSES = (mode) => [[false, mode], [true, mode], [true, MODES.find((m) => m !== mode)]];

/** The phone's Menu dims the page behind it and never hides it: the kit's scrim, in forced colors as thick in the page's colour. */
async function holdScrim(app, tag, mode, sys) {
  const { scrim, page } = await app.run(`(() => { const e = document.querySelector('.onb .onb-sheet'); return { scrim: __g.rgba(getComputedStyle(e).backgroundColor), page: ${sys ? `__g.rgba(${J(sys.Canvas)})` : "null"} }; })()`);
  const alpha = mode === "ink" ? 0.56 : 0.32;
  assert.ok(Math.abs(scrim[3] - alpha) < 0.01, `${tag}: the Menu's scrim is ${scrim[3]} thick, not ${alpha}`);
  assert.deepEqual(scrim.slice(0, 3), sys ? page.slice(0, 3) : [18, 19, 17], `${tag}: the Menu's scrim`);
}

/** Tailscale's setup in `within`: framed on its own, flat in a card and in the guide's panel, its command framed in each; every word of it read. */
async function holdSetup(app, within, sys, tag) {
  const boxes = await app.run(`[...document.querySelectorAll('${within} details.ptsu')].map((e) => {
    const of = (x) => { const s = getComputedStyle(x); return { fca: s.forcedColorAdjust, edge: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].join(' '), ink: s.borderTopColor, pad: s.padding }; };
    const inkOf = (sel) => [...new Set([...e.querySelectorAll(sel)].map((x) => getComputedStyle(x).color))];
    return { card: !!e.closest('.pcn, .onb-pairw'), box: of(e), cmd: [...e.querySelectorAll('.pcm')].map(of), says: inkOf('summary, summary *'), words: inkOf('code, code *, p'), copy: inkOf('.pcm > .ib, .pcm > .ib svg'), ground: getComputedStyle(e).backgroundColor };
  })`);
  assert.ok(boxes.length && boxes.some((b) => b.cmd.length), `${tag}: a setup with its command`);
  for (const b of boxes) {
    const { ink, ...box } = b.box;
    assert.deepEqual(box, b.card ? { fca: "auto", edge: "0px 0px 0px 0px", pad: "0px" } : { fca: "auto", edge: "1px 1px 1px 1px", pad: "11px 13px" }, `${tag}: the setup's box`);
    if (!b.card) assert.equal(ink, sys.CanvasText, `${tag}: the setup's frame`);
    for (const c of b.cmd) assert.deepEqual(c, { fca: "auto", edge: "1px 1px 1px 1px", ink: sys.CanvasText, pad: "7px 5px 7px 13px" }, `${tag}: the command's frame`);
    // The line that opens it is one to press: the browser gives it the system's link colour.
    assert.deepEqual(b.says, [sys.LinkText], `${tag}: what the setup says`);
    assert.deepEqual(b.words, b.cmd.length ? [sys.CanvasText] : b.words.filter((c) => c === sys.CanvasText), `${tag}: the setup's words`);
    if (b.cmd.length) assert.deepEqual(b.copy, [sys.ButtonText], `${tag}: the command's Copy`);
  }
}

/** The setup as it is laid in what holds it, in the app's own colours: no box of its own, its line a finger's 44 tall under
 *  one, its words 8px off the command, and the command level with its Copy. */
async function holdLaid(app, within, v, tag) {
  const boxes = await app.run(`[...document.querySelectorAll('${within} details.ptsu')].map((e) => {
    const s = getComputedStyle(e), r = (x) => x.getBoundingClientRect(), mid = (x) => r(x).top + r(x).height / 2;
    const cmd = e.querySelector('.pcm'), words = e.querySelector(':scope > .q');
    return { own: [s.padding, s.borderTopWidth, s.backgroundColor], line: r(e.querySelector('summary')).height, gap: cmd && words ? Math.round((r(cmd).top - r(words).bottom) * 10) / 10 : null, off: cmd ? Math.abs(mid(cmd.querySelector('code')) - mid(cmd)) : 0 };
  })`);
  assert.ok(boxes.length, `${tag}: a setup`);
  for (const b of boxes) {
    assert.deepEqual(b.own, ["0px", "0px", CLEAR], `${tag}: the setup lies flat`);
    if (v.finger) assert.ok(b.line >= 44, `${tag}: the setup's line is ${b.line} tall, under a finger's 44`);
    if (b.gap !== null) assert.equal(b.gap, 8, `${tag}: from the setup's words to its command`);
    assert.ok(b.off < 1, `${tag}: the command is ${b.off}px off the middle of its box`);
  }
  return boxes;
}

/** While a phone's Menu is open the page under it does not scroll, nor lay its scrollbar on it. Its title names it, Close stands
 *  at its head, and the way out of the guide is one pill as wide as the rows, at its foot. */
async function holdMenu(app, tag) {
  const m = await app.run(`(() => {
    const s = document.querySelector('.onb .onb-sheet-in'), r = (x) => s.querySelector(x).getBoundingClientRect();
    const x = r('.onb-sheet-h > [aria-label="Close"]'), row = r('.onb-st'), foot = r('.onb-later');
    return { flow: getComputedStyle(document.querySelector('.onbw')).overflowY, said: document.getElementById(s.getAttribute('aria-labelledby'))?.textContent, close: [x.width, x.height], over: x.bottom <= row.top, foot: [foot.left - row.left, foot.right - row.right, foot.height], last: s.lastElementChild === s.querySelector('.onb-later') };
  })()`);
  assert.deepEqual(m, { flow: "hidden", said: "Set up Pill", close: [44, 44], over: true, foot: [0, 0, 44], last: true }, `${tag}: the Menu`);
}

// Each scene is opened once in each mode and repainted for each palette; its fades are put at their end, not waited for: two
// minutes at most on a heavy-job machine. Its own limit, over the suite's three minutes, is for one several times slower.
for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast tells every control's state in every step, at rest, focused and pointed at; without it nothing is drawn or moved`, { skip: !live && "CHROME is not set", timeout: 600_000 }, async (t) => {
    const app = await openGuide(v, { signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const seen = new Set();
      await app.send("DOM.enable", {});
      await app.send("CSS.enable", {});
      /** Under the pointer as the inspector holds it there, itself and what it stands in, read, and let go. */
      const pointedAt = async (selector, read = "__g.paint") => {
        const { root } = await app.send("DOM.getDocument", { depth: 0 });
        const ids = [];
        for (const one of [selector, `:has(> ${selector})`]) ids.push((await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: one })).nodeId);
        assert.ok(ids[0], selector);
        const hold = (states) => Promise.all(ids.filter(Boolean).map((nodeId) => app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states })));
        await hold(["hover"]);
        const e = await app.run(`(${SETTLE} ? ${read}(document.querySelector(${J(selector)})) : null)`);
        await hold([]);
        assert.ok(e, `${selector}: never settled`);
        return e;
      };
      /** The element an expression gives, named `[data-pointed]` for `pointedAt`. */
      const point = (e) => app.run(`(() => { for (const x of document.querySelectorAll('[data-pointed]')) x.removeAttribute('data-pointed'); (${e}).setAttribute('data-pointed', ''); return true; })()`);
      /** Send keeps the primary's own ink and fill under the pointer in the guide's colours; one that cannot be pressed stays quiet. */
      const holdSend = async (selector, tag) => {
        const kit = await app.run(`(() => { const b = document.querySelector(${J(selector)}); const e = document.createElement('i'); b.parentElement.append(e); const of = (c) => { e.style.color = 'var(' + c + ')'; return getComputedStyle(e).color; }; const out = { button: of('--button'), ink: of('--on-button'), quiet: of('--text-2'), step: of('--onb-step') }; e.remove(); return out; })()`);
        const e = await pointedAt(selector);
        const off = await app.run(`document.querySelector(${J(selector)}).matches(':disabled, [aria-disabled="true"]')`);
        assert.deepEqual([e.bg, e.ink], off ? [kit.step, kit.quiet] : [kit.button, kit.ink], `${tag}: ${selector} under the pointer`);
        assert.notEqual(e.ink, e.bg, `${tag}: ${selector}: its arrow is seen under the pointer`);
        seen.add(off ? "Send off, pointed at" : "Send, pointed at");
      };
      for (const mode of MODES)
        for (const scene of SCENES.filter((s) => !s.phone || v.view === "phone")) {
          let before, switchesBefore;
          await openScene(app, scene, { ...v, mode, forced: false });
          if (scene.name === "welcome") await app.run(`(document.querySelector('.onb .onb-body').insertAdjacentHTML('beforeend', ${J(STATES)}), true)`);
          // The states of the app's own controls no scene is in, each beside the one it is of.
          const beside = (sel, change) => app.run(`(() => { const b = document.querySelector(${J(sel)}); const c = b.cloneNode(true); (${change})(c); b.after(c); return true; })()`);
          const shut = `(c) => { for (const x of c.matches('button') ? [c] : c.querySelectorAll('button, select')) x.disabled = true; }`;
          // Add waits on the form's fields: beside it, one that does not.
          if (scene.name === "harness-provider") {
            await beside(".onb .onb-hx .stfa > .btn.pri", `(c) => { c.disabled = false; c.removeAttribute('aria-disabled'); }`);
            await beside(".onb .onb-hx .stf .sel.pd-sel", shut);
            // And a choice that waits on the member (`data-fault`), able to be made and not.
            await beside(".onb .onb-hx .stf .sel.pd-sel", `(c) => { c.dataset.fault = ''; }`);
            await beside(".onb .onb-hx .stf .sel.pd-sel", `(c) => { c.dataset.fault = ''; (${shut})(c); }`);
          }
          if (scene.name === "harness-picked") await beside(".onb .onb-hx .sel.hx-sel", shut);
          if (scene.name === "harness-sign-out") await beside(".onb .onb-hx .pcf .btn.pri.dng", shut);
          if (scene.name === "devices-asking") await beside(".onb .onb-pairw .ppa", shut);
          await still(app);
          for (const [on, scheme] of PASSES(mode)) {
            const tag = `${v.view} ${mode}${scheme === mode ? "" : ` on the system's ${scheme}`} ${scene.name} ${on ? "forced" : "normal"}`;
            if (on) await repaint(app, { ...v, mode, scheme, forced: on });
            const sys = await app.run(PROBE);
            const held = HELD(sys);
            const kinds = J(held.map(([sel]) => sel));
            const all = await app.run(`__g.read(${kinds})`);
            const boxes = await app.run(`__g.boxes()`);
            const switches = await app.run(`__g.switches('.onb')`);
            assert.ok(all.length > 3 && boxes.length > 40, `${tag}: ${all.length} controls, ${boxes.length} boxes`);
            if (!on) {
              before = boxes;
              switchesBefore = switches;
              // The app's red action has an edge of its own.
              for (const e of all) if (!held[e.kind][0].includes(".dng")) assert.equal(e.shadow, "none", `${tag}: flat: ${e.say}`);
              assert.deepEqual(await app.run(`__g.lockup()`), [mode === "ink", mode === "paper"], `${tag}: the app's own lockup`);
              if (!v.finger && scene.name === "welcome") for (const a of ["not(:disabled,[aria-disabled])", "is(:disabled)", 'is([aria-disabled="true"])']) await holdSend(`.onb #hc-states .onb-snd:${a}`, tag);
              if (!v.finger && scene.name === "tour-draft") await holdSend(".onb .onb-mini button.onb-snd", tag);
              if (scene.name === "menu") (await holdScrim(app, tag, mode, null), await holdMenu(app, tag));
              if (scene.name === "devices-tailscale") await holdLaid(app, ".onb .onb-pairw", v, tag);
              continue;
            }

            // Nothing moves. A line whose words changed between the two (a countdown) is passed over.
            assert.deepEqual(boxes.map((b) => b[0]), before.map((b) => b[0]), `${tag}: the same parts`);
            let same = 0;
            for (const [i, b] of boxes.entries()) {
              if (b[1] !== before[i][1]) continue;
              assert.deepEqual([b[0], ...b.slice(2)], [before[i][0], ...before[i].slice(2)], `${tag}: nothing moves`);
              same++;
            }
            assert.ok(same > 40, `${tag}: ${same} compared`);

            // Nothing that opts out, and no icon, keeps a colour of Pill's; the lockup is the one for the system's palette.
            const strays = await app.run(`__g.strays(${J(Object.values(sys))})`);
            assert.ok(strays.read > 10, `${tag}: ${strays.read} read`);
            assert.deepEqual(strays.out, [], `${tag}: only the system's colours`);
            assert.deepEqual(await app.run(`__g.lockup()`), [scheme === "ink", scheme === "paper"], `${tag}: the lockup for the system's palette`);

            if (scene.name === "menu") await holdScrim(app, tag, mode, sys);

            // The kit's switch: at rest, focused and pointed at, the size it was.
            assert.deepEqual(switches.map((e) => e.size), switchesBefore.map((e) => e.size), `${tag}: every switch its size`);
            for (const e of switches) (holdSwitch(e, sys, tag), seen.add(stateOf(e)));
            for (const e of await app.run(`__g.switches('.onb', true)`)) holdSwitch(e, sys, `${tag}, focused`);
            if (scene.name === "welcome" && !v.finger)
              for (const row of [":not(.u-toggle) >", ".u-toggle >"]) for (const a of ["not(:disabled, [aria-disabled])", "is(:disabled)"]) {
                await point(`document.querySelector('.onb #hc-states ${row} .u-switch:${a}')`);
                holdSwitch(await pointedAt("[data-pointed]", "__g.switchOf"), sys, `${tag}, under the pointer`);
              }

            const hold = (e, how) => {
              const [sel, bg, ink, rest] = held[e.kind];
              const shadow = e.focused && rest === HAIR(sys.ButtonBorder) && /\.onb-in|select/.test(sel) ? LINE(sys.Highlight) : rest;
              const say = `${tag}: ${sel}${how}: ${e.say}`;
              assert.deepEqual([e.bg, e.shadow, e.opacity], [bg, shadow, "1"], say);
              if (ink) assert.deepEqual([e.ink, ...e.words.filter((c) => c !== ink)], [ink], say);
              if (e.options?.length) assert.deepEqual(e.options, [`${sys.Field} / ${ink}`], `${say}: its options`);
              if (e.chevron) assert.equal(e.chevron, ink, `${say}: its chevron`);
            };
            for (const e of all) {
              seen.add(e.kind);
              hold(e, "");
            }

            // Focused as a keyboard focuses it, the first of each kind says what it said, a field by its line too.
            const met = [...new Set(all.map((e) => e.kind))];
            for (const e of await app.run(`__g.focused(${kinds}, ${J(met)})`)) hold(e, ", focused");

            // What holds others: a frame of the system's ink, while something in it has the focus too; its own words the browser's.
            const frames = await app.run(`${J(FRAMES)}.flatMap(([sel, sides]) => __g.all(sel).map((e) => { const s = getComputedStyle(e); return { sel, sides, fca: s.forcedColorAdjust, inside: [...e.querySelectorAll('span, p, b, small, h1, div')].filter((x) => !x.closest('button, a, .onb-seg, .onb-lanes, .trk, .btn, .chip, .onb-ib, .onb-chip, .onb-dock [aria-current], .sel-v')).every((x) => getComputedStyle(x).forcedColorAdjust === 'auto'), widths: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].join(' '), top: s.borderTopColor }; }))`);
            for (const f of frames) {
              assert.deepEqual([f.fca, f.inside, f.top, f.widths], ["auto", true, sys.CanvasText, f.sides], `${tag}: ${f.sel}`);
              seen.add(f.sel);
            }
            if (scene.name === "devices-tailscale") await holdSetup(app, ".onb", sys, tag);
            const mini = await app.run(`(() => { const e = document.querySelector('.onb .onb-wrap > .onb-mini'); if (!e) return null; const s = getComputedStyle(e, '::after'); return [getComputedStyle(e).forcedColorAdjust, s.borderTopWidth, s.borderTopColor, s.width === e.clientWidth + 'px']; })()`);
            if (mini) assert.deepEqual(mini, ["auto", "1px", sys.CanvasText, true], `${tag}: the miniature`);

            // The rail's current icon under a finger: painted 32px in its 44, clear of the frame.
            const rail = v.finger ? await app.run(`(() => { const e = document.querySelector('.onb .onb-mini .onb-rl[aria-current=true]'); if (!e?.checkVisibility()) return null; const s = getComputedStyle(e), r = e.getBoundingClientRect(); return [s.backgroundClip, r.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), r.height - parseFloat(s.paddingTop) - parseFloat(s.paddingBottom), r.width, r.height]; })()`) : null;
            if (rail) assert.deepEqual(rail, ["content-box", 32, 32, 44, 44], `${tag}: the rail's icon`);
            if (v.view === "tablet") assert.ok(rail, `${tag}: the rail has its current icon`);

            // Under the pointer the app's own controls say what they said, where they stand.
            if (!v.finger) {
              for (const kind of met) {
                if (!POINTED.test(held[kind][0])) continue;
                await point(`__g.first(${kinds}, ${kind})`);
                hold({ kind, say: held[kind][0], words: [], ...(await pointedAt("[data-pointed]")) }, ", under the pointer");
              }
              if (scene.name === "tour-at")
                for (const [selector, ...want] of [
                  [`.onb .onb-menu button`, sys.Highlight, sys.HighlightText, "none"],
                  [`.onb .onb-cpr button.onb-ib:not(.onb-snd)`, CLEAR, sys.ButtonText, HAIR(sys.ButtonBorder)],
                ]) {
                  const e = await pointedAt(selector);
                  assert.deepEqual([e.bg, e.ink, e.shadow, e.opacity], [...want, "1"], `${tag}: ${selector} under the pointer`);
                }
            }

            // What is chosen keeps its colours under it, a quiet button takes its edge.
            if (scene.name === "welcome" && !v.finger) {
              for (const [sel, ...want] of [
                [".onb-btn.pri", sys.Highlight, sys.HighlightText, "none"],
                [".onb-btn.q", CLEAR, sys.ButtonText, HAIR(sys.ButtonBorder)],
                [".onb-btn.q[disabled]", CLEAR, sys.GrayText, "none"],
                [".onb-btn.sm", sys.ButtonFace, sys.ButtonText, HAIR(sys.ButtonBorder)],
                ['.onb-chip[aria-pressed="true"]', sys.Highlight, sys.HighlightText, "none"],
                ['.onb-st[aria-current="step"]', sys.Highlight, sys.HighlightText, "none"],
                [`.onb-seg > ${ITEM}[aria-checked="true"]`, sys.Highlight, sys.HighlightText, "none"],
                [`.onb-opts > ${ITEM}[aria-checked="true"]`, sys.Highlight, sys.HighlightText, "none"],
                [`.onb-opts > ${ITEM}[aria-disabled="true"][aria-checked="false"]`, CLEAR, sys.GrayText, "none"],
              ]) {
                const selector = `.onb #hc-states ${sel}`;
                const e = await pointedAt(selector);
                assert.deepEqual([e.bg, e.ink, e.shadow, e.opacity], [...want, "1"], `${tag}: ${sel} under the pointer`);
              }
            }
          }
        }
      // Places' Connection: the setup lies flat in its card, its command framed, and nothing moves.
      for (const mode of MODES) {
        await clear(app);
        await openPage(app, CONNECTION, { ...v, mode, forced: false });
        const read = `[...document.querySelectorAll('.us-page .pcn > li, .us-page .pcn > li *')].filter((e) => !e.parentElement.closest('svg') && e.checkVisibility()).map((e) => { const r = e.getBoundingClientRect(); return [e.tagName + '.' + (e.getAttribute('class') ?? ''), ...[r.left, r.top, r.width, r.height].map((n) => Math.round(n * 10) / 10)]; })`;
        const before = await app.run(read);
        assert.ok(before.length > 20, `${v.view} ${mode} connection: ${before.length} boxes`);
        const laid = await holdLaid(app, ".us-page .pcn", v, `${v.view} ${mode} connection`);
        assert.ok(laid.some((b) => b.gap !== null), `${v.view} ${mode} connection: words over a command`);
        for (const [, scheme] of PASSES(mode).slice(1)) {
          const tag = `${v.view} ${mode} on the system's ${scheme} connection`;
          await repaint(app, { ...v, mode, scheme, forced: true });
          const sys = await app.run(PROBE);
          assert.deepEqual(await app.run(read), before, `${tag}: nothing moves`);
          await holdSetup(app, ".us-page .pcn", sys, tag);
          const switches = await app.run(`__g.switches('.us-page .pcn')`);
          assert.ok(switches.some((e) => e.off), `${tag}: one that cannot be turned`);
          for (const e of switches) holdSwitch(e, sys, tag);
        }
      }
      // Every kind was met, so none is held to nothing: a phone has no rail or sidebar, a wider screen no Menu.
      const kinds = HELD({}).map(([sel]) => sel);
      const missed = [...kinds.filter((_, i) => !seen.has(i)), ...[...FRAMES.map(([sel]) => sel), ...MET(v)].filter((sel) => !seen.has(sel))];
      const known = [...(v.view === "phone" ? [] : [".onb-sheet-in", ".onb-solo .onb-phone"]), ...(v.finger ? [] : kinds.filter((sel) => sel.includes(".sel-v")))];
      assert.deepEqual(missed.filter((sel) => !known.includes(sel)), [], `${v.view}: every control was met`);
    } finally {
      await clear(app).catch(() => {});
      await app.close();
    }
  });

// The rebuilt guide shows the same setup in the same panel: one phone is enough, the rules are the same at every width.
test("in the rebuilt guide too, Tailscale's setup lies flat in its panel, its command framed in High Contrast", { skip: !live && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const v = VIEWS.find((x) => x.view === "phone");
  const app = await openGuide(v, { signal: t.signal, flow: true });
  try {
    for (const mode of MODES) {
      await openFlow(app, { ...v, mode, forced: false });
      await holdLaid(app, ".ofl .onb-pairw", v, `the rebuilt guide ${mode}`);
      for (const [, scheme] of PASSES(mode).slice(1)) {
        await repaint(app, { ...v, mode, scheme, forced: true });
        await holdSetup(app, ".ofl .onb-pairw", await app.run(PROBE), `the rebuilt guide ${mode} on the system's ${scheme}`);
      }
    }
  } finally {
    await app.close();
  }
});
