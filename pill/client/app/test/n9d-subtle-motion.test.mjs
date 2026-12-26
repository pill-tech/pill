// Wave N9d (waves/active #49297), the small motion's rules without a page: the engine's arithmetic (kit/motion.ts), when
// it may play at all, and its stylesheet read as source (design/motion.css): every rule that moves something under
// `prefers-reduced-motion: no-preference`, only the compositor's properties moved, nothing that runs at rest. In the
// real app: n9d-subtle-motion-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const M = await load("kit/motion");
const css = bare(src("design/motion.css"));

/** The rule of a row a finger let go of (its body). */
const SWIPED = /:root:not\(\[data-u-still\]\) \.bd li:is\(\[data-sw="open"\], \[data-sw="close"\]\) > \.row \{([^}]*)\}/;

/** The rules that give the kit's switch's knob, or its stretch (`::after`), a transition. */
const KNOB = /[^{}]*\.u-switch(?::not\([^)]*\))? > i(?:::after)? \{[^}]*transition\s*:[^}]*\}/g;

/** The block that opens at `at` (its braces matched), and where it ends. */
function block(text, at) {
  let depth = 0;
  for (let i = text.indexOf("{", at); i < text.length; i++) {
    if (text[i] === "{") depth++;
    else if (text[i] === "}" && --depth === 0) return [text.slice(text.indexOf("{", at) + 1, i), i + 1];
  }
  throw new Error("unclosed block");
}

test("a fill's cut: the four sides of a choice on its track, there and read back", () => {
  const track = { top: 98, left: 48, width: 204, height: 36 };
  const one = { top: 102, left: 52, width: 80, height: 28 };
  const two = { top: 102, left: 132, width: 116, height: 28 };
  assert.deepEqual(M.sidesOf(one, track), [4, 120, 4, 4]);
  assert.deepEqual(M.sidesOf(two, track), [4, 4, 4, 84]);
  assert.equal(M.insetOf([4, 120, 4, 4], 14), "inset(4px 120px 4px 4px round 14px)");
  // As a browser computes it: the short forms, with and without the corners.
  assert.deepEqual(M.readInset("inset(4px 120px 4px 4px round 14px)"), [4, 120, 4, 4]);
  assert.deepEqual(M.readInset("inset(4px 60.5px 4px 33.25px)"), [4, 60.5, 4, 33.25]);
  assert.deepEqual(M.readInset("inset(4px 12px round 14px)"), [4, 12, 4, 12]);
  assert.deepEqual(M.readInset("inset(4px)"), [4, 4, 4, 4]);
  assert.deepEqual(M.readInset("inset(-1.2px 0px 3px)"), [-1.2, 0, 3, 0]);
  for (const v of ["none", "", null, undefined, "circle(4px)", "inset(auto)"]) assert.equal(M.readInset(v), null, String(v));
});

test("a colour that paints nothing is no fill to glide", () => {
  for (const c of ["transparent", "rgba(0, 0, 0, 0)", "rgba(18, 19, 17, 0.0)", "color(srgb 0 0 0 / 0)", "", null]) assert.equal(M.clear(c), true, String(c));
  for (const c of ["rgb(18, 19, 17)", "rgba(18, 19, 17, 0.4)", "color(srgb 0.1 0.1 0.1)", "color(srgb 0 0 0 / 0.5)", "rgb(0, 0, 0)"]) assert.equal(M.clear(c), false, c);
});

test("a fold's parts are uncovered between its own line and what follows, in step with both", () => {
  // Opened down: what follows (at 300) starts 120px over its place, at 180, where the fold's body begins.
  const next = { at: 300, dy: -120 };
  assert.deepEqual(M.uncover({ top: 180, bottom: 300 }, null, next), [0, 120]);
  // Two parts under one line: the second starts wholly under it, and both end whole.
  assert.deepEqual(M.uncover({ top: 180, bottom: 220 }, null, next), [0, 40]);
  assert.deepEqual(M.uncover({ top: 224, bottom: 300 }, null, next), [0, 120]);
  // Room left under the body: it is whole a little before what follows comes to rest.
  assert.deepEqual(M.uncover({ top: 180, bottom: 292 }, null, next), [0, 112]);
  // Opened up (a strip on the composer): its line's foot (at 400) starts 80px under its place.
  assert.deepEqual(M.uncover({ top: 400, bottom: 480 }, { at: 400, dy: 80 }, null), [80, 0]);
  // Nothing around it moved: nothing cut.
  assert.deepEqual(M.uncover({ top: 10, bottom: 20 }, null, null), [0, 0]);
});

test("a sheet leaves in proportion to its height, never slowly", () => {
  assert.equal(M.sheetOutMs(640), 280);
  assert.equal(M.sheetOutMs(2000), 280);
  assert.equal(M.sheetOutMs(80), 179);
  assert.ok(M.sheetOutMs(520) > M.sheetOutMs(430));
  for (const ms of [M.GLIDE_MS, M.FOLD_MS, M.SWAP_MS, M.LAND_MS, M.SENT_MS, M.LAUNCH_MS, M.PANE_MS, ...Object.values(M.LEAVE_MS)]) assert.ok(ms <= 320, `${ms} ms`);
  for (const ms of [M.LEAVE_MS.pop, M.LEAVE_MS.window, M.LEAVE_MS.drawer]) assert.ok(ms < 200, "a way out is quicker than any way in");
});

test("what stood on the page already starts from the size it has: no motion shrinks it in one frame", () => {
  const played = [];
  const el = { animate: (k, o) => (played.push([k, o]), { cancel() {} }) };
  const win = globalThis.window;
  globalThis.window = { matchMedia: () => ({ matches: false }) };
  try {
    M.pop(el);
    M.beat(el);
    M.beat(el, M.BEAT.count);
  } finally {
    globalThis.window = win;
  }
  assert.equal(played.length, 3);
  for (const [k] of played) assert.deepEqual([k[0].scale, k.at(-1).scale], [1, 1], JSON.stringify(k));
  // A mark is pressed in; a place or a count only swells (the finger's own press is letting it go meanwhile).
  assert.ok(played[0][0][1].scale < 1);
  assert.ok(played.slice(1).every(([k]) => k.every((f) => f.scale >= 1)) && M.BEAT.count > M.BEAT.place);
});

test("a change is a hand's only within a moment of its press", () => {
  M.noteHand(null, false, 1000);
  assert.equal(M.handled(M.HAND_MS, 1000), true);
  assert.equal(M.handled(M.HAND_MS, 1000 + M.HAND_MS), true);
  assert.equal(M.handled(M.HAND_MS, 1001 + M.HAND_MS), false);
  M.noteHand(null, false, -Infinity);
  assert.equal(M.handled(M.HAND_MS, 0), false, "none yet");
});

test("a message sent is shown arriving once, only as it is sent, and not again after its files' bubble", () => {
  const played = [];
  const el = () => ({ animate: (k, o) => (played.push([k, o]), { cancel() {} }), closest: () => null });
  const was = globalThis.matchMedia;
  const win = globalThis.window;
  globalThis.window = { matchMedia: () => ({ matches: false }) };
  try {
    M.noteHand(null, false, -Infinity);
    M.arriveSent(el(), "channel", 10_000, 10_050);
    assert.equal(played.length, 0, "no hand sent it: a contact's words, waiting for a turn");
    M.noteHand(null, false);
    M.arriveSent(el(), "a", 10_000, 10_050);
    assert.equal(played.length, 1);
    assert.equal(played[0][1].fill, "none");
    M.arriveSent(el(), "a", 10_000, 10_060);
    assert.equal(played.length, 1, "drawn again: it stands");
    M.arriveSent(el(), "b", 10_000, 20_000);
    assert.equal(played.length, 1, "sent long ago: it stands");
    M.relaySent();
    M.arriveSent(el(), "c", 30_000, 30_000);
    assert.equal(played.length, 1, "it took the place of a bubble already there");
  } finally {
    globalThis.window = win;
    globalThis.matchMedia = was;
  }
});

test("the stylesheet: loaded last but for the outlines' sheet, its tokens said once", () => {
  const main = src("main.tsx");
  const order = [...main.matchAll(/^import "(\.\/design\/[^"]+\.css)";$/gm)].map((m) => m[1]);
  assert.deepEqual(order.slice(-2), ["./design/motion.css", "./design/no-focus-outline.css"]);
  assert.match(main, /const stopMotion = startMotion\(\);\nimport\.meta\.hot\?\.dispose\(stopMotion\);/);
  for (const t of ["--u-ease-spring", "--u-ease-tactile", "--u-ease-settle", "--u-press", "--u-release", "--u-turn-t", "--u-pop-in", "--u-pop-seen", "--u-pop-out"]) assert.match(css, new RegExp(`${t}:\\s*[^;]+;`), t);
  // The spring overshoots by under 2%: weight, never a bounce; and a browser with no `linear()` never sees one.
  const at = css.indexOf("@supports (transition-timing-function: linear(0, 1))");
  assert.ok(at > 0);
  const points = /linear\(([^)]+)\)/.exec(block(css, at)[0])[1].split(",").map(Number);
  assert.equal(points[0], 0);
  assert.equal(points.at(-1), 1);
  assert.ok(Math.max(...points) < 1.02 && Math.max(...points) > 1, String(Math.max(...points)));
  assert.equal(css.match(/linear\(0, 0\./g).length, 1, "the curve is said in one place");
  const ms = (t) => parseFloat(new RegExp(`${t}:\\s*([\\d.]+)ms`).exec(css)[1]);
  assert.ok(ms("--u-pop-out") < ms("--u-pop-in") && ms("--u-press") < ms("--u-release"), "out faster than in, down faster than back");
});

test("the stylesheet: nothing moves but with motion asked for, and only on the compositor", () => {
  const at = css.indexOf("@media (prefers-reduced-motion: no-preference)");
  assert.ok(at > 0);
  const [inside, end] = block(css, at);
  const outside = css.slice(0, at) + css.slice(end);
  assert.doesNotMatch(outside, /(?:^|[\s;{])(?:animation\s*:(?!\s*none\b)|(?:translate|scale|transform)\s*:)/, "no motion outside the query");
  assert.equal([...outside.matchAll(/transition\s*:\s*([^;]+);/g)].every((m) => /^none\b/.test(m[1])), true);
  assert.doesNotMatch(css, /infinite/, "nothing runs at rest");
  assert.doesNotMatch(css, /will-change/);
  // Every rule in it also stands down for a page that asked for none (a test's).
  const flat = inside.replace(/@(?:media|starting-style)[^{]*\{/g, "");
  for (const [, sel] of flat.matchAll(/(?<=^|[};])\s*([^{}@;]+)\{/g)) for (const s of splitTop(sel)) assert.match(s.trim(), /^(?::root|html\[data-u-at="phone"\]):not\(\[data-u-still\]\) /, s.trim());
  // `box-shadow`: the hover lift's shade (pointer-hover.css, a trackpad on an iPad), said again beside the press.
  // `border-color`: the ring round the dock's Health dot, which takes the colour of the pill under it.
  const FREE = new Set(["none", "transform", "translate", "scale", "opacity", "background-color", "border-color", "color", "fill", "box-shadow"]);
  // One rule is not this sheet's own motion: a swiped row's face makes its room as settle-touch.css says (below). And one
  // small dot goes by its place, since a transform knows no start or end: the kit's switch's knob, and its stretch
  // (`KNOB`): that one property, on those two alone, and the rest of what they say held as everything else is.
  const knobs = [...inside.matchAll(KNOB)];
  assert.equal(knobs.length, 3, "the knob, its stretch at rest and pressed");
  for (const [rule] of knobs) assert.equal(rule.match(/inset-inline-start (?:260ms|var\(--u-(?:press|release)\)) var\(--u-ease-(?:spring|tactile)\)/g)?.length, 1, rule);
  const rest = inside.replace(SWIPED, "").replace(KNOB, (rule) => rule.replace(/inset-inline-start (?:260ms|var\(--u-(?:press|release)\)) var\(--u-ease-(?:spring|tactile)\)/, "none"));
  assert.doesNotMatch(rest, /transition\s*:[^;]*inset/, "nothing else goes by its place");
  for (const [, v] of rest.matchAll(/(?:^|[\s;{])transition\s*:\s*([^;]+);/g)) for (const part of splitTop(v)) assert.ok(FREE.has(part.trim().split(/\s+/)[0]), `transition of ${part.trim()}`);
});

test("the stylesheet: what it lies over keeps its own motion (a swiped row, the lift on an iPad with a trackpad)", () => {
  // `.bd .row`'s highlight outweighs settle-touch.css's `max-width` and ties with swipe-row.css's `translate`: both said again.
  const swiped = SWIPED.exec(css)?.[1] ?? "";
  const parts = splitTop(/transition:\s*([^;]+);/.exec(swiped)?.[1] ?? "").map((x) => x.trim().replace(/\s+/g, " "));
  assert.deepEqual(parts, ["max-width 0.22s cubic-bezier(0.16, 1, 0.3, 1)", "translate 0.22s cubic-bezier(0.16, 1, 0.3, 1)", "background-color 140ms linear"]);
  assert.match(src("design/settle-touch.css"), /\.bd li:is\(\[data-sw=open\],\[data-sw=close\]\)>:is\(\.row,[^)]*\)\{transition:max-width \.22s cubic-bezier\(\.16,1,\.3,1\)\}/, "as it says there");
  assert.match(src("design/swipe-row.css"), /li\[data-sw-dir=right\]:is\(\[data-sw=open\],\[data-sw=close\]\)>:not\(\.ra,\.sw-lead\)\{transition:translate \.22s cubic-bezier\(\.16,1,\.3,1\)\}/, "and there");
  // Lit from its actions' end too (one surface with them), at once; never a row being swiped, whose ease that would end.
  assert.match(css, /\.bd li\.trw:not\(\[data-sw\]\):is\(:hover, :focus-within\) > \.row::before \{\s*transition-duration: 0s;/);
  // It outweighs the pressed row's `0s` (0,5,0), a finger still on it as it is let go.
  assert.ok(css.indexOf('li:is([data-sw="open"], [data-sw="close"]) > .row') > css.indexOf(".row):is(:hover, :active, [data-highlighted], [aria-current])"));

  const coarse = block(css, css.indexOf("@media (hover: none) and (pointer: coarse)"))[0];
  const [rest, pressed] = [...coarse.matchAll(/transition(?:-duration)?:\s*([^;]+);/g)].map((m) => splitTop(m[1]).map((x) => x.trim()));
  assert.deepEqual(rest.map((x) => x.split(" ")[0]), ["scale", "translate", "box-shadow", "opacity", "background-color", "color"]);
  assert.equal(pressed.length, rest.length, "one time for each, in the same order");
});

test("a switch's knob never fades through its track's own grey: its ink turns at once, when the track is as far from the one as from the other", () => {
  const u = bare(src("design/unified.css"));
  const role = (r, from) => {
    const v = new RegExp(`${r}:\\s*([^;]+);`).exec(u.slice(u.indexOf(from)))[1].trim();
    const named = /^var\((--[\w-]+)\)$/.exec(v);
    return named ? role(named[1], ":root") : v;
  };
  const lum = (hex) => {
    const h = /^#([0-9a-f]{6})$/i.exec(hex);
    assert.ok(h, `a plain colour: ${hex}`);
    const [r, g, b] = [0, 2, 4].map((i) => parseInt(h[1].slice(i, i + 2), 16));
    return 0.299 * r + 0.587 * g + 0.114 * b;
  };
  const knob = /\.u-switch > i \{\s*transition:\s*inset-inline-start 260ms var\(--u-ease-spring\),\s*background-color 1ms linear (\d+)ms;/.exec(css);
  const on = /\.u-switch\[aria-checked="true"\] > i \{\s*transition-delay: 0s, (\d+)ms;/.exec(css);
  assert.ok(knob && on, "said once each");
  const FADE = 120;
  assert.match(css, /\.u-toggle > \.u-switch::after \{\s*transition: background-color var\(--u-fast\) linear;/);
  // The off track is a wash of the text over whatever it sits on, deeper under a mouse, the knob a step nearer the text.
  const share = (r, from) => Number(/^([\d.]+)%$/.exec(role(r, from))[1]) / 100;
  const over = /--u-switch-knob: color-mix\(in srgb, var\(--u-text\) (\d+)%, var\(--u-text-2\)\);/.exec(u);
  assert.match(u, /--u-switch-track: color-mix\(in srgb, var\(--u-text\) var\(--u-switch-mix\), transparent\);/);
  assert.ok(over, "the knob's own step under a mouse");
  // What a light frame's `--control` is (app.css), a surface of its own there.
  const float = /\[data-mode=paper\]\{--control:(#[0-9A-F]{6})\}/i.exec(src("design/app.css"))[1];
  const mix = (a, b, t) => a + (b - a) * t;
  for (const [mode, from] of [["Dark", ":root {"], ["Light", 'html[data-mode="paper"]']]) {
    const [text, text2, track1, knob1] = ["--u-text", "--u-text-2", "--u-button", "--u-on-button"].map((r) => lum(role(r, from)));
    const surfaces = ["--u-ground", "--u-panel", "--u-control"].map((r) => [r, lum(role(r, from))]);
    if (mode === "Light") surfaces.push(["--control", lum(float)]);
    for (const [on_, surface] of surfaces)
      for (const [hand, wash, step] of [["", "--u-switch-mix", 0], [", hovered", "--u-switch-mix-hover", Number(over[1]) / 100]]) {
        const [track0, knob0] = [mix(surface, text, share(wash, from)), mix(text2, text, step)];
        for (const [turn, a, b, was, now, at] of [["on", track0, track1, knob0, knob1, Number(on[1])], ["off", track1, track0, knob1, knob0, Number(knob[1])]]) {
          const least = Math.min(...Array.from({ length: FADE + 1 }, (_, t) => Math.abs(mix(a, b, t / FADE) - (t < at ? was : now))));
          assert.ok(least > 55, `${mode} on ${on_}${hand}, turning ${turn}: the knob is ${least.toFixed(0)} of 255 from its track at the least`);
        }
      }
  }
});

test("a fill in a track comes to rest and never past it; what fades does so evenly, and a sheet's scrim keeps step with it", () => {
  const e = src("kit/motion.ts");
  assert.match(e, /duration: GLIDE_MS, easing: token\("--u-ease-settle", EASE_SETTLE\)/);
  const settle = /--u-ease-settle:\s*cubic-bezier\(([^)]+)\)/.exec(css)[1].split(",").map(Number);
  assert.ok(settle[1] <= 1 && settle[3] <= 1, "no overshoot");
  assert.match(e, /easing: sheet \? easing : "linear"/);
  assert.match(e, /play\(pic, "fade", \[\{ opacity: 1 \}, \{ opacity: 0 \}\], \{ duration: ms, easing: "linear" \}, done\)/);
  assert.match(css, /html\[data-u-at="phone"\]:not\(\[data-u-still\]\) \.u-scrim \{\s*animation-timing-function: var\(--u-ease-nav\);/);
});

test("the kit's switch turns with the page by its knob's own place, and its stretch with it: no rule for right to left alone, no physical side", () => {
  for (const f of ["design/unified.css", "design/motion.css"])
    for (const [, sel, body] of bare(src(f)).matchAll(/([^{}]*\.u-switch[^{}]*)\{([^{}]*)\}/g)) {
      assert.doesNotMatch(sel, /\[dir|:dir\(/, `${f}: ${sel.trim()}`);
      if (/ > i(?:::after)?\s*$/.test(sel)) assert.doesNotMatch(body, /(?:^|[\s;])(?:translate|transform|left|right)\s*:|\btransition\s*:[^;]*\b(?:translate|transform|left|right)\b/, `${f}: ${sel.trim()}`);
    }
});

test("the engine: the page's own rules", () => {
  const e = bare(src("kit/motion.ts")).replace(/^\s*\/\/.*$/gm, "");
  // One way to play, dropped at its end; no frame or timer kept going.
  assert.equal(e.match(/\.animate\(/g).length, 1);
  assert.match(e, /el\.animate\(frames, \{ \.\.\.opts, id: MOTION_ID, fill: "none" \}\)/);
  assert.doesNotMatch(e, /setInterval|will-change|willChange/);
  assert.equal(e.match(/setTimeout\(/g).length, 1, "the leaving picture's own end alone");
  // One observer, of attributes only: a turn streaming in (nodes, text) never wakes it.
  const seen = /seen\.observe\(root, \{([^}]*)\}\)/.exec(e)[1];
  assert.match(seen, /attributes: true/);
  assert.doesNotMatch(seen, /childList|characterData/);
  // Keyframes: the compositor's properties.
  for (const [, k] of e.matchAll(/\b(width|height|margin|padding|top|left|right|bottom)\s*:\s*`?[^,;}]*\}\s*,\s*\{/g)) assert.fail(`a keyframe of ${k}`);
});

test("a tick is felt for the finger's own press alone: none for a script's click, another control's change or a stale touch", async () => {
  const [E, H] = await loadMany(["kit/motion", "platform/haptics"]);
  const felt = [];
  let clock = 0;
  const was = ["Element", "HTMLInputElement", "HTMLSelectElement", "MutationObserver", "performance"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  const on = {};
  class Element {
    constructor(over = {}) {
      Object.assign(this, { isConnected: true, dataset: {}, matches: () => false, querySelector: () => null, closest: () => null, contains: (o) => o === this }, over);
    }
  }
  class Input extends Element {}
  let told;
  Object.assign(globalThis, { Element, HTMLInputElement: Input });
  globalThis.MutationObserver = class {
    constructor(f) {
      told = f;
    }
    observe() {}
    disconnect() {}
  };
  Object.defineProperty(globalThis, "performance", { value: { now: () => clock }, configurable: true, writable: true });
  H.setHaptics({ bridge: null, now: () => clock, record: felt });
  const stop = E.startMotion({ documentElement: { dataset: {} }, addEventListener: (t, f) => (on[t] = f), removeEventListener() {} });
  try {
    const box = new Input({ type: "checkbox", checked: false });
    const label = new Element({ contains: (o) => o === label || o === box || o === words, closest: (s) => (s === "label" ? label : null) });
    const words = new Element({ closest: (s) => (s === "label" ? label : null) });
    box.closest = (s) => (s === "label" ? label : null);
    const elsewhere = new Element();
    const touch = (target) => on.pointerdown({ target, pointerType: "touch" });
    clock = 1000;
    touch(words);
    on.click({ target: words });
    on.change({ target: box });
    assert.equal(felt.length, 1, "the finger on its words");
    // A click a script makes soon after a finger pressed something else.
    clock = 5000;
    touch(elsewhere);
    clock = 5200;
    on.click({ target: box });
    on.change({ target: box });
    assert.equal(felt.length, 1, "a script's click is felt by no one");
    // A change told of long after the last touch, on the same control.
    clock = 9000;
    touch(words);
    clock = 12_000;
    on.change({ target: box });
    assert.equal(felt.length, 1, "nor a change told of long after");
    // A synced switch, a finger elsewhere just now; then its own.
    const sw = new Element({ getAttribute: (a) => ({ role: "switch", "aria-checked": "true" })[a] ?? null });
    const rec = [{ target: sw, attributeName: "aria-checked", oldValue: "false" }];
    clock = 20_000;
    touch(elsewhere);
    told(rec);
    assert.equal(felt.length, 1, "a switch turned from another device");
    touch(sw);
    told(rec);
    assert.equal(felt.length, 2, "and one under the finger");
  } finally {
    stop();
    H.resetHaptics();
    for (const [k, d] of was) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
  }
});

test("a secret's field is masked unless its own form says it is plain", () => {
  const e = src("kit/motion.ts");
  assert.match(e, /\.vf-in:not\(\[data-u-plain\]\)/, "a card's number, or a secret its eye shows, has no other mark");
  // Said by the plain ones alone: a label and a name, never a field of the secret itself.
  const said = ["settings/VaultAdd.tsx", "settings/VaultEntry.tsx", "settings/VaultSources.tsx", "settings/VaultSourceWizard.tsx", "settings/vaultForm.tsx", "secret-form/SecretForm.tsx", "secret-form/TypedSecretFields.tsx"].map((f) => [f, [...src(f).matchAll(/<(?:input|textarea)\s(?:[^>]|=>)*?data-u-plain=""/g)].map((m) => /id=(?:"([^"]+)"|\{([^}]+)\})/.exec(m[0])?.slice(1).find(Boolean))]);
  assert.deepEqual(Object.fromEntries(said), {
    "settings/VaultAdd.tsx": ["vt-label", "vt-name"],
    // A login's addresses; its username stays masked with its password, as a password manager's field is.
    "settings/VaultEntry.tsx": ["vt-ed-urls"],
    // A credential's Client ID is masked: the only field of a source's that is not sealed, and it is half of a key.
    "settings/VaultSources.tsx": [],
    "settings/VaultSourceWizard.tsx": [],
    // PlainField, which says of itself that it is never a secret's.
    "settings/vaultForm.tsx": ["props.id"],
    "secret-form/SecretForm.tsx": ["vf-label"],
    "secret-form/TypedSecretFields.tsx": [],
  });
});

test("an overlay on its way out takes no key: the closed ones are passed over", () => {
  for (const f of ["thread/ThreadLayout.tsx", "thread/SessionScreenshotStrip.tsx", "thread/TurnScrubber.tsx", "thread/Thread.tsx"]) {
    const s = src(f);
    for (const [q] of s.matchAll(/querySelector\('[^']*(?:\[role="menu"\]|menu-content\])[^']*'\)/g)) assert.match(q, /(?:\[role="menu"\]|:popover-open):not\(\[data-closed\]\)/, `${f}: ${q}`);
  }
  // A recording's look (every overlay that is inert: closed, or only a picture).
  assert.match(src("dictation/escape.ts"), /const over = \(el: Element\) => !el\.contains\(bar\) && !el\.closest\("\[inert\]"\) &&/);
  // The context menu's own: a picture of a menu is none opening, and none to close.
  assert.match(src("kit/ContextMenuHost.tsx"), /t\.closest\("\.cxm-layer, \[data-u-leave\]"\)\) return;/);
  assert.match(src("kit/ContextMenu.tsx"), /if \(el\.matches\("\[data-closed\], \[data-u-leave\]"\)\) continue;/);
});

/** Splits at the commas outside any bracket. */
function splitTop(s) {
  const out = [""];
  let depth = 0;
  for (const c of s) {
    if (c === "(" || c === "[") depth++;
    if (c === ")" || c === "]") depth--;
    if (c === "," && !depth) out.push("");
    else out[out.length - 1] += c;
  }
  return out;
}
