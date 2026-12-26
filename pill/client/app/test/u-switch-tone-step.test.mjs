// The kit's switch (`.u-switch`, and the Toggle's track drawn as its ::after under a finger or on the phone) is a flat
// tone step on its surface, never a ring (rules: Pill geometry, flat tone steps & unified composers;
// itm_01MAF4WF0QFFVCPWDAGZG1ZV9C). Read from design/unified.css itself: no rule that draws a switch or its track
// sets a box-shadow or a border, the off track is the one switch token, that token is drawn again on a frame that says
// its mode (`.pd[data-mode]`), each mode tunes its mix so track and knob read on every surface, a hover changes tokens
// only (it never paints the Toggle's 44px button), and the track keeps its capsule. Windows' forced colors have their own
// drawing, held apart. The live look and the computed style are u-switch-tone-step-shots.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const css = readFileSync(join(APP, "src", "design", "unified.css"), "utf8");

/**
 * Every rule at any depth of nesting, comments dropped: `{ sel, at, body }`. `sel` is the selector as written, a nested
 * one under its parent's (`html[data-u-at="phone"] .u-switch` for `.u-switch` inside `html[data-u-at="phone"] { }`);
 * `at` the at-rules round it; `body` its declarations without its nested rules.
 */
function rules(text) {
  const src = text.replace(/\/\*[\s\S]*?\*\//g, "");
  const out = [];
  const stack = [];
  let start = 0;
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === "{") {
      const head = src.slice(start, i).trim().replace(/\s+/g, " ");
      const parent = stack.filter((s) => !s.head.startsWith("@")).map((s) => s.head);
      const at = stack.filter((s) => s.head.startsWith("@")).map((s) => s.head);
      stack.push({ head, sel: head.startsWith("@") ? "" : [...parent, head].join(" "), at, body: "" });
      start = i + 1;
    } else if (c === "}") {
      const r = stack.pop();
      r.body += src.slice(start, i);
      if (!r.head.startsWith("@")) out.push({ sel: r.sel, at: r.at.join(" "), body: r.body.trim() });
      start = i + 1;
    } else if (c === ";" && stack.length) {
      stack[stack.length - 1].body += src.slice(start, i + 1);
      start = i + 1;
    }
  }
  return out;
}
const all = rules(css);
const decl = (body, prop) => [...body.matchAll(new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+);`, "g"))].map((m) => m[1].trim());
/** A selector list's selectors, cut at its own commas only: `:not(a, b)` and `:where(a, b)` stay whole. */
function selectors(sel) {
  const out = [];
  let depth = 0;
  let from = 0;
  for (let i = 0; i <= sel.length; i++) {
    const c = sel[i];
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (i === sel.length || (c === "," && depth === 0)) {
      out.push(sel.slice(from, i).trim());
      from = i + 1;
    }
  }
  return out;
}
/** `sel` with every `:where(...)` taken out, however deep its parentheses go: what is left is what has weight. */
function unwhere(sel) {
  let out = "";
  for (let i = 0; i < sel.length; i++) {
    if (!sel.startsWith(":where(", i)) {
      out += sel[i];
      continue;
    }
    let depth = 0;
    for (i += ":where".length; i < sel.length; i++) {
      if (sel[i] === "(") depth++;
      else if (sel[i] === ")" && --depth === 0) break;
    }
  }
  return out;
}
const SWITCH = /\.u-switch(?![\w-])/;
/** Every rule that names the switch; Windows' forced colors (their own drawing, tested below) apart. */
const named = all.filter((r) => SWITCH.test(r.sel));
const standard = named.filter((r) => !/forced-colors/.test(r.at));
const forced = named.filter((r) => /forced-colors/.test(r.at));
/** The rules that draw a switch's track or its Toggle's track (not its knob `> i`, not its tap area `::before`). */
const track = standard.filter((r) => selectors(r.sel).some((s) => SWITCH.test(s) && !/>\s*i$|::before$/.test(s)));
const EDGES = ["border-width", "border-color", "border-style", "border-top", "border-right", "border-bottom", "border-left", "border-block", "border-inline", "border-image", "outline", "filter"];

test("the switch's track rules are found (the ratchet reads something)", () => {
  const sels = track.map((r) => r.sel);
  assert.ok(sels.includes(".u-switch"), sels.join("\n"));
  assert.ok(sels.some((s) => s === ".u-toggle > .u-switch::after"), sels.join("\n"));
  assert.ok(sels.some((s) => s === 'html[data-u-at="phone"] .u-toggle > .u-switch::after'), sels.join("\n"));
  assert.ok(track.length >= 8, `${track.length} rules`);
  assert.deepEqual(selectors(":where(.a:not(.b, .c)):hover, .d > i"), [":where(.a:not(.b, .c)):hover", ".d > i"]);
  assert.equal(unwhere(":where(.a:not(.b, .c)):hover > :where(.d)"), ":hover > ");
});

test("no part of a switch draws a ring, a shadow or a border: track, knob or tap area", () => {
  for (const r of standard) {
    assert.deepEqual(decl(r.body, "box-shadow"), [], `${r.sel} sets a box-shadow`);
    assert.ok(!/inset\s+0\s+0\s+0\s+1px/.test(r.body), `${r.sel} draws an inset ring`);
    for (const b of decl(r.body, "border")) assert.match(b, /^(0|none)$/, `${r.sel} sets border: ${b}`);
    if (/:focus-visible/.test(r.sel)) continue; // the keyboard's focus ring is the one outline kept
    for (const p of EDGES) assert.deepEqual(decl(r.body, p), [], `${r.sel} sets ${p}`);
  }
});

test("off, the track is the switch token; on, the primary action's; under a finger and on the phone too", () => {
  const bg = (sel) => track.filter((r) => r.sel === sel).flatMap((r) => decl(r.body, "background"));
  assert.deepEqual(bg(".u-switch"), ["var(--u-switch-track)"]);
  assert.deepEqual(bg(".u-toggle > .u-switch::after"), ["var(--u-switch-track)"]);
  assert.deepEqual(bg('html[data-u-at="phone"] .u-toggle > .u-switch::after'), ["var(--u-switch-track)"]);
  assert.deepEqual(bg('.u-switch[aria-checked="true"]'), ["var(--u-button)"]);
  assert.deepEqual(bg('.u-toggle > .u-switch[aria-checked="true"]::after'), ["var(--u-button)"]);
  assert.deepEqual(bg('html[data-u-at="phone"] .u-toggle > .u-switch[aria-checked="true"]::after'), ["var(--u-button)"]);
  // The 44px button round a Toggle's track stays bare.
  assert.deepEqual(bg(".u-toggle > .u-switch"), ["none"]);
  assert.deepEqual(bg('html[data-u-at="phone"] .u-toggle > .u-switch'), ["none"]);
  // Nothing else paints a track, in any spelling: the context's step (`--u-step`) vanished on a panel without
  // .u-on-panel and inverted on Paper's.
  for (const r of track) {
    for (const v of decl(r.body, "background")) assert.ok(["var(--u-switch-track)", "var(--u-button)", "none"].includes(v), `${r.sel} draws background: ${v}`);
    for (const p of ["background-color", "background-image"]) assert.deepEqual(decl(r.body, p), [], `${r.sel} sets ${p}`);
  }
});

test("a hover steps the off track by its tokens, for a mouse only, from the switch or its row", () => {
  const hover = standard.filter((r) => /:hover/.test(r.sel));
  assert.ok(hover.length >= 1, "a hover rule");
  for (const r of hover) {
    assert.match(r.at, /\(hover: hover\)/, `${r.sel} hovers outside @media (hover: hover)`);
    for (const s of selectors(r.sel).filter((x) => /:hover/.test(x) && SWITCH.test(x) && !/::after$/.test(x))) {
      // A tablet with a trackpad is coarse and hovers: `.u-toggle > .u-switch { background: none }` must win there.
      assert.ok(!SWITCH.test(unwhere(s)), `${s}: .u-switch has weight outside :where()`);
      for (const p of ["background", "background-color", "background-image"]) assert.deepEqual(decl(r.body, p), [], `${s} paints ${p}, so a Toggle's 44px button could be painted`);
    }
  }
  const step = hover.filter((r) => decl(r.body, "--u-switch-track").includes("var(--u-switch-track-hover)"));
  assert.equal(step.length, 1, "one rule steps the track");
  assert.deepEqual(decl(step[0].body, "--u-switch-knob"), ["color-mix(in srgb, var(--u-text) 25%, var(--u-text-2))"]);
  const [own, row, ...more] = selectors(step[0].sel);
  assert.deepEqual(more, []);
  assert.match(own, /^:where\(\.u-switch:not\(.+\)\):hover$/);
  assert.match(row, /^:where\(\.u-toggle:not\(\[data-disabled\]\)\):hover\s*>\s*:where\(\.u-switch:not\(.+\)\)$/);
  // Never on, never one that cannot be pressed, never while what it sent is out.
  for (const s of [own, row]) for (const no of [":disabled", '[aria-disabled="true"]', '[aria-checked="true"]', '[aria-busy="true"]']) assert.ok(s.includes(no), `${s} leaves out ${no}`);
  // The knob reads the token the hover sets, the second text colour otherwise.
  const knob = standard.filter((r) => r.sel === ".u-switch > i").flatMap((r) => decl(r.body, "background"));
  assert.deepEqual(knob, ["var(--u-switch-knob, var(--u-text-2))"]);
});

test("in Windows' forced colors a switch is drawn in the system's colors, off and on apart", () => {
  const sets = (prop) => forced.filter((r) => r.sel === ".u-switch").flatMap((r) => decl(r.body, prop));
  assert.deepEqual(sets("--u-switch-track"), ["linear-gradient(ButtonFace, ButtonFace) content-box, ButtonText"]);
  assert.deepEqual(sets("--u-switch-knob"), ["ButtonText"]);
  assert.deepEqual(sets("--u-button"), ["Highlight"]);
  assert.deepEqual(sets("--u-on-button"), ["HighlightText"]);
  // One that cannot be turned: the system's disabled ink, hollow or filled as before, and never dimmed. Its weight is over
  // `.u-switch:disabled`'s, and over the later rule's for `[aria-disabled="true"]` (K21).
  const DEAD = '.u-switch.u-switch:is(:disabled, [aria-disabled="true"])';
  const dead = forced.filter((r) => r.sel === DEAD);
  assert.equal(dead.length, 1, forced.map((r) => r.sel).join("\n"));
  assert.deepEqual(
    ["--u-switch-track", "--u-switch-knob", "--u-button", "--u-on-button", "opacity"].map((prop) => decl(dead[0].body, prop)),
    [["linear-gradient(ButtonFace, ButtonFace) content-box, GrayText"], ["GrayText"], ["GrayText"], ["Canvas"], ["1"]],
  );
  assert.ok(all.indexOf(dead[0]) > all.indexOf(forced.find((r) => r.sel === ".u-switch")), "after the switch's own");
  const weight = (sel) => unwhere(sel).replace(/:(?:is|not)\([^)]*\)/g, ".x").match(/\.[\w-]+|\[[^\]]*\]|(?<!:):(?!:)[\w-]+/g)?.length ?? 0;
  assert.deepEqual([weight(DEAD), weight(".u-switch:disabled"), weight(':is(.u-btn, .u-switch)[aria-disabled="true"]')], [3, 2, 2]);
  const dims = standard.filter((r) => decl(r.body, "opacity").length);
  assert.ok(dims.length >= 2, "what dims a switch");
  for (const r of dims) for (const one of selectors(r.sel)) assert.ok(weight(one) < weight(DEAD), `${one} still dims it`);
  // Left to the browser, a gradient is dropped in forced colors: off would be a filled track with its knob lost on it.
  assert.deepEqual(sets("forced-color-adjust"), ["none"]);
  // The 1px edge is the padding round the hollow, on the switch and on a Toggle's drawn track.
  const pad = forced.filter((r) => decl(r.body, "padding").includes("1px")).flatMap((r) => selectors(r.sel));
  assert.deepEqual(pad.sort(), [".u-switch", ".u-switch::after"]);
  // An outline would go with the focus (no-focus-outline.css), and a border would move the knob.
  for (const r of forced) for (const p of ["outline", "border"]) assert.deepEqual(decl(r.body, p), [], `${r.sel} sets ${p}`);
});

test("the switch tokens: tuned per mode, drawn on the root and again on a frame that says its mode", () => {
  const body = (sel) => all.filter((r) => r.sel === sel && !r.at.includes("hover")).map((r) => r.body).join("\n");
  const one = (sel, prop) => {
    const v = decl(body(sel), prop);
    assert.equal(v.length, 1, `${sel} ${prop}: ${JSON.stringify(v)}`);
    return v[0];
  };
  const TRACK = "color-mix(in srgb, var(--u-text) var(--u-switch-mix), transparent)";
  const HOVER = "color-mix(in srgb, var(--u-text) var(--u-switch-mix-hover), transparent)";
  // Drawn where a custom property is computed: on the root and on every frame that says its mode (the root's would keep the root's mode).
  for (const sel of [":root", ".pd[data-mode]"]) {
    assert.equal(one(sel, "--u-switch-track"), TRACK, sel);
    assert.equal(one(sel, "--u-switch-track-hover"), HOVER, sel);
  }
  const pct = (sel, prop) => Number(one(sel, prop).replace("%", ""));
  const modes = { dark: ":root", light: 'html[data-mode="paper"], .pd[data-mode="paper"]', darkInLight: 'html[data-mode="paper"] .pd[data-mode="ink"]' };
  for (const [name, sel] of Object.entries(modes)) {
    const mix = pct(sel, "--u-switch-mix");
    const hov = pct(sel, "--u-switch-mix-hover");
    assert.ok(mix >= 12 && mix <= 24, `${name}: --u-switch-mix ${mix}%`);
    assert.ok(hov > mix && hov - mix <= 10, `${name}: hover ${hov}% one step over ${mix}%`);
  }
  // What a mode's own colours make of it, on each surface a switch may sit on (WCAG's contrast; opaque, sRGB).
  const prop = (sel, name) => decl(body(sel), name).at(-1);
  const colours = (sel) => {
    const value = (name) => prop(sel, name) ?? prop(":root", name);
    const hex = (v) => (/^var\((--[\w-]+)\)$/.test(v) ? hex(value(v.slice(4, -1))) : [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16) / 255));
    return (name) => hex(`var(${name})`);
  };
  const mixed = (top, under, share) => top.map((v, i) => v * share + under[i] * (1 - share));
  const lum = (c) => c.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const ratio = (x, y) => (Math.max(lum(x), lum(y)) + 0.05) / (Math.min(lum(x), lum(y)) + 0.05);
  const dim = Number(one(":root", "--u-dim"));
  for (const [name, sel] of Object.entries(modes)) {
    const of = colours(sel);
    const [text, knob] = [of("--u-text"), of("--u-text-2")];
    for (const on of ["--u-ground", "--u-panel", "--u-control"]) {
      const surface = of(on);
      const off = mixed(text, surface, pct(sel, "--u-switch-mix") / 100);
      const hov = mixed(text, surface, pct(sel, "--u-switch-mix-hover") / 100);
      const holds = (what, got, least) => assert.ok(got >= least, `${name} on ${on}: ${what} ${got.toFixed(2)}:1, under ${least}`);
      holds("off track off its surface", ratio(off, surface), 1.5);
      holds("hover a step past off", ratio(hov, off), 1.12);
      holds("dimmed track off its surface", ratio(mixed(off, surface, dim), surface), 1.18);
      holds("knob off the track", ratio(knob, off), 3);
      holds("knob off the hovered track", ratio(mixed(text, knob, 0.25), hov), 3);
    }
  }
  // A Dark frame under a Light root mixes as Dark does.
  assert.equal(pct(modes.darkInLight, "--u-switch-mix"), pct(modes.dark, "--u-switch-mix"));
  assert.equal(pct(modes.darkInLight, "--u-switch-mix-hover"), pct(modes.dark, "--u-switch-mix-hover"));
});

test("the track keeps its capsule, its sizes, its states and its RTL knob", () => {
  const body = (sel) => all.filter((r) => r.sel === sel && !/hover|forced-colors/.test(r.at)).map((r) => r.body).join("\n");
  assert.deepEqual(decl(body(".u-switch"), "border-radius"), ["var(--u-r-pill)"]);
  assert.deepEqual(decl(body(".u-toggle > .u-switch::after"), "border-radius"), ["var(--u-r-pill)"]);
  assert.deepEqual(decl(body('html[data-u-at="phone"] .u-toggle > .u-switch::after'), "border-radius"), ["var(--u-r-pill)"]);
  assert.deepEqual([decl(body(".u-switch"), "width"), decl(body(".u-switch"), "height")], [["32px"], ["20px"]]);
  assert.match(body(".u-switch:disabled"), /opacity: var\(--u-dim\);/);
  assert.match(css, /:is\(\.u-btn, \.u-ib, \.u-menu-i, \.u-row, \.u-switch\)\[aria-disabled="true"\] \{\s*opacity: var\(--u-dim\);/);
  assert.match(body(".u-toggle > .u-switch:focus-visible::after"), /outline: 2px solid var\(--u-text\);/);
  assert.match(body('html[data-u-at="phone"] .u-toggle > .u-switch:focus-visible::after'), /outline: 2px solid var\(--u-text\);/);
  // The knob by the words' own direction, `dir` or CSS `direction` alike: from the track's start while off, to 3px off
  // its end while on, never by a physical side, a translateX or a `[dir=rtl]` rule of its own (itm_01MAFY6G3HVXCJHE8B3DX5AEWJ).
  const start = (sel) => decl(body(sel), "inset-inline-start");
  const PHONE = 'html[data-u-at="phone"] ';
  const OFF = "calc(44px - var(--u-sw-w) + 3px)";
  const ON = "calc(44px - var(--u-sw-w) + 3px + var(--u-sw-on))";
  for (const [sel, off, on] of [
    [".u-switch", "3px", "15px"],
    [`${PHONE}.u-switch`, "3px", "19px"],
    [".u-toggle > .u-switch", OFF, ON],
    [`${PHONE}.u-toggle > .u-switch`, OFF, ON],
  ]) {
    assert.deepEqual(start(`${sel} > i`), [off], `${sel}, off`);
    assert.deepEqual(start(`${sel}[aria-checked="true"] > i`), [on], `${sel}, on`);
  }
  // On, 3px are left at the end too: the track less the knob less where it starts.
  const px = (sel, prop) => parseFloat(decl(body(sel), prop)[0]);
  for (const at of ["", PHONE]) {
    assert.equal(px(`${at}.u-switch`, "width") - px(`${at}.u-switch > i`, "width") - parseFloat(start(`${at}.u-switch[aria-checked="true"] > i`)[0]), 3, `${at}the switch`);
    const of = (prop) => px(`${at}.u-toggle > .u-switch`, prop);
    assert.equal(of("--u-sw-w") - of("--u-sw-k") - of("--u-sw-on") - 3, 3, `${at}the Toggle's`);
    assert.equal(of("--u-sw-w"), px(`${at}.u-switch`, "width"), `${at}one track, drawn two ways`);
  }
  const knobs = named.filter((r) => selectors(r.sel).some((s) => />\s*i$/.test(s)));
  assert.ok(knobs.length >= 8, `${knobs.length} knob rules`);
  for (const r of knobs) {
    for (const p of ["left", "right", "inset", "transform", "translate"]) assert.deepEqual(decl(r.body, p), [], `${r.sel} sets ${p}`);
    assert.doesNotMatch(r.sel, /\[dir|:dir\(/, `${r.sel}: a rule for right to left alone`);
  }
  assert.deepEqual(decl(body(".u-switch > i"), "transition"), ["inset-inline-start var(--u-fast) var(--u-ease-out), background var(--u-fast) linear"]);
  for (const sel of [".u-toggle > .u-switch", 'html[data-u-at="phone"] .u-toggle > .u-switch']) {
    assert.match(body(sel), /width: 44px;\s*height: 44px;/, sel);
  }
});

/** Every file under `dir` whose name ends in `ext`. */
const files = (dir, ext) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name), ext) : e.name.endsWith(ext) ? [join(dir, e.name)] : []));
const SRC = join(APP, "src");

/** Each `class=` a screen gives: a string, or what is between its braces, however deep they go. */
function classesOf(text) {
  const out = [];
  for (const m of text.matchAll(/\bclass=(?=["{])/g)) {
    const from = m.index + m[0].length;
    if (text[from] === '"') {
      out.push(text.slice(from, text.indexOf('"', from + 1) + 1));
      continue;
    }
    let depth = 0;
    for (let i = from; i < text.length; i++) {
      if (text[i] === "{") depth++;
      else if (text[i] === "}" && --depth === 0) {
        out.push(text.slice(from + 1, i));
        break;
      }
    }
  }
  return out;
}
/** Whether a `class=` names the class `name`: a word of a string or a template, or an object's key. A variable is not one. */
function names(value, name) {
  const words = [...value.matchAll(/"([^"]*)"|'([^']*)'|`((?:\$\{[^}]*\}|[^`])*)`/g)].flatMap((m) => (m[1] ?? m[2] ?? m[3].replace(/\$\{[^}]*\}/g, " ")).split(/\s+/));
  return words.includes(name) || new RegExp(`[{,]\\s*${name}\\s*:`).test(value);
}
/** The name a screen gives the library's `Switch`, whatever it imports beside it; null when it imports none. */
function switchTag(text) {
  const from = /import\s*\{([^}]*)\}\s*from\s*"@ui-sdk\/solid\/switch"/.exec(text)?.[1] ?? "";
  const as = from.split(",").map((s) => /^(?:type\s+)?Switch(?:\s+as\s+(\w+))?$/.exec(s.trim())).find(Boolean);
  return as ? as[1] ?? "Switch" : null;
}

test("the ratchet below reads a class and an import however they are written", () => {
  for (const s of ['class="sw"', 'class="a sw b"', "class={{ sw: true }}", 'class={{ a: x(), "sw": on() }}', "class={`sw ${a}`}", "class={`a ${b ? 1 : 2} sw`}", 'class={on() ? "sw" : "x"}']) assert.ok(classesOf(s).some((c) => names(c, "sw")), s);
  for (const s of ['class="sw-lead"', 'class="dlv-sw"', "class={sw()}", "class={{ [sw]: true }}", 'class={sw ? "a" : "b"}']) assert.ok(!classesOf(s).some((c) => names(c, "sw")), s);
  for (const [s, tag] of [["{ Switch }", "Switch"], ["{ Switch as Toggle }", "Toggle"], ["{ Switch, SwitchThumb }", "Switch"], ["{\n  SwitchThumb,\n  Switch as T,\n}", "T"], ["{ SwitchThumb }", null]]) assert.equal(switchTag(`import ${s} from "@ui-sdk/solid/switch";`), tag, s);
});

test("one switch in the app: the older skins (`.sw`, `.onb-sw`: a green track, a white knob with a shadow) are gone, and every switch has the kit's knob", () => {
  const sheets = files(SRC, ".css");
  const screens = files(SRC, ".tsx");
  assert.ok(sheets.length > 20 && screens.length > 50, `${sheets.length} sheets, ${screens.length} screens`);
  for (const f of sheets) {
    const text = readFileSync(f, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    const old = text.match(/[^{}]*\.(?:sw|onb-sw)(?![\w-])[^{}]*\{|var\(--sw-off\)|--sw-off\s*:/g);
    assert.equal(old, null, `${f}: ${old?.[0].trim()}`);
  }
  let seen = 0;
  for (const f of screens) {
    const text = readFileSync(f, "utf8");
    for (const c of classesOf(text)) for (const old of ["sw", "onb-sw"]) assert.ok(!names(c, old), `${f}: the older switch's class: ${c.slice(0, 120)}`);
    // The library's Switch, by the name this file gives it: each one is `.u-switch` with its knob, the `<i />`, inside.
    const tag = switchTag(text);
    if (!tag) continue;
    // Each from its opening to the next one's: its own class first, and its knob before its own close.
    for (const part of text.split(new RegExp(`<${tag}(?=\\s)`)).slice(1)) {
      seen++;
      assert.match(classesOf(part)[0] ?? "", /["` ]u-switch["` ]/, `${f}: a switch with a look of its own: ${part.slice(0, 120)}`);
      assert.match(part, new RegExp(`<i />\\s*</${tag}>`), `${f}: a switch with no knob: ${part.slice(0, 120)}`);
    }
  }
  assert.ok(seen >= 30, `${seen} switches read`);
});

test("a switch no Toggle's row holds has a mouse's target round its track, and a finger's and the phone's take over from it", () => {
  const taps = standard.filter((r) => selectors(r.sel).some((s) => /\.u-switch::before$/.test(s)));
  const mouse = taps.filter((r) => r.sel === ":where(:not(.u-toggle)) > .u-switch::before");
  assert.equal(mouse.length, 1, taps.map((r) => r.sel).join("\n"));
  assert.equal(mouse[0].at.length, 0, `for every pointer: ${mouse[0].at}`);
  assert.deepEqual([decl(mouse[0].body, "content"), decl(mouse[0].body, "position"), decl(mouse[0].body, "inset")], [['""'], ["absolute"], ["-6px -4px"]]);
  // At the finger's own weight (one class), so the later rule wins: the finger's stands after it.
  assert.equal(unwhere(mouse[0].sel).replace(/^\s*>\s*/, ""), ".u-switch::before");
  const finger = taps.find((r) => r.sel === ".u-switch::before" && /pointer: coarse/.test(r.at));
  assert.deepEqual(decl(finger?.body ?? "", "inset"), ["-12px -6px"]);
  assert.ok(all.indexOf(finger) > all.indexOf(mouse[0]), "the finger's after the mouse's");
});

test("an ask's screen keeps its gap and foot to itself: `.bd .akv` is said of `.main` alone, never of the Assistant's setting rows", () => {
  const said = files(SRC, ".css").flatMap((f) => rules(readFileSync(f, "utf8")).flatMap((r) => selectors(r.sel).filter((s) => /^\.bd \.akv(?![\w-])[^\s>+~]*$/.test(s)).map((s) => [f, s, `${r.body};`])));
  assert.ok(said.length >= 1, "the ask's screen is spaced");
  for (const [f, s] of said) assert.match(s, /^\.bd \.akv(?::where\(\.main\)|\.main)/, `${f}: ${s}`);
  assert.ok(said.some(([, , b]) => decl(b, "gap").includes("16px") && decl(b, "padding-bottom").includes("48px")), "its gap and its foot");
});
