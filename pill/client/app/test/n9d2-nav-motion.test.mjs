// Wave N9d-2, going somewhere, without a page: the arithmetic of the mark that glides to the place open (kit/motion.ts
// `glideMark`), which moves bring a screen up at all (kit/arriving.ts `comesUp`), the styles the two lean on, and Wave
// N9d's Review 2 Minors 1 to 4. In the real app: n9d2-nav-motion-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const bare = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
const [M, N] = await loadMany(["kit/motion", "kit/navMotion"]);
const A = await load("kit/arriving", { "../route": "const hashOf = (p) => JSON.stringify(p);" });

const box = (top, left = 0, width = 200, height = 32) => ({ top, left, width, height });

test("the mark, asked again part way, goes on from where it is", () => {
  assert.deepEqual(M.along(box(0), box(100), 0.25), box(25));
  assert.deepEqual(M.along(box(0, 0, 200, 32), box(100, 0, 200, 64), 0.5), box(50, 0, 200, 48));
});

test("a row left scrolled out of sight: the mark sets out from just past the edge it is beyond, never from further", () => {
  const view = box(400, 0, 240, 300);
  assert.equal(M.reined(box(0), view).top, 368, "above: a row's height over the top edge");
  assert.equal(M.reined(box(4000), view).top, 700, "below: at the foot");
  assert.equal(M.reined(box(500), view).top, 500, "in sight: where it is");
  assert.equal(M.reined(box(390), view).top, 390, "part in sight: where it is");
  // A phone's rail, scrolled across.
  assert.equal(M.reined(box(0, 0, 44, 44), box(0, 300, 390, 44)).left, 256);
});

test("a tile still pressed as the mark sets out: the mark goes to the size the tile comes to rest at, about its middle", () => {
  assert.deepEqual(M.unpressed(box(102.2, 6.2, 39.6, 39.6), "0.9"), box(100, 4, 44, 44));
  assert.deepEqual(M.unpressed(box(10, 0, 98, 30), "0.98 1"), box(10, -1, 100, 30), "each way by its own");
  for (const none of ["none", "1", "", undefined]) assert.deepEqual(M.unpressed(box(10, 4, 44, 44), none), box(10, 4, 44, 44), String(none));
});

test("a thread's name is faded out where its actions' plate hid it: the plate's opaque part, from whichever end it stands at", () => {
  const row = box(0, 60, 260);
  assert.equal(M.endUnder(row, box(0, 248, 68), false), 60, "4px in from the end, 68 wide, 12 of them its fade");
  assert.equal(M.endUnder(row, box(0, 64, 68), true), 60, "right to left, from the left");
  assert.equal(M.endUnder(row, box(0, 319, 1), false), 0);
});

test("which way a move went: along the axis its mark went, none for one that stood", () => {
  assert.deepEqual(N.wayOf(box(0), box(64)), { x: 0, y: 1 });
  assert.deepEqual(N.wayOf(box(64), box(0)), { x: 0, y: -1 });
  assert.deepEqual(N.wayOf(box(0, 210), box(0, 70)), { x: -1, y: 0 });
  assert.deepEqual(N.wayOf(box(0), box(0.4)), { x: 0, y: 0 });
});

test("a screen comes up only where nothing else shows it: never a phone's push or pop, a swipe carried, a file's own growing", () => {
  const at = (kind, more = {}) => ({ project: null, screen: { kind, ...more } });
  const move = (over = {}) => ({ dir: "none", carried: false, sending: false, from: at("runs"), to: at("wiki"), ...over });
  assert.equal(A.comesUp(move(), false), true);
  assert.equal(A.comesUp(move({ dir: "push" }), false), false);
  assert.equal(A.comesUp(move({ dir: "pop" }), false), false);
  assert.equal(A.comesUp(move({ carried: true }), false), false, "the finger, or the browser, carried it");
  assert.equal(A.comesUp(move(), true), false, "a file grows from its card");
  assert.equal(A.comesUp(move({ handing: true, from: at("needs", { ask: "a" }), to: at("needs", { ask: "b" }) }), false), false, "an ask handed on to the next (N9e)");
  assert.equal(A.comesUp(move({ from: at("needs"), to: at("needs", { ask: "a" }) }), false), true, "one opened from the list");
  assert.equal(A.comesUp(move({ sending: true, from: at("new"), to: at("thread", { id: "t" }) }), false), false, "a first message: its words growing are what is seen");
  // Home's composer, a project's overview's, any other screen's: the same first message.
  for (const kind of ["none", "overview", "outcome"]) assert.equal(A.comesUp(move({ sending: true, from: at(kind), to: at("thread", { id: "t" }) }), false), false, `sent from ${kind}`);
  assert.equal(A.comesUp(move({ sending: true, from: at("overview"), to: at("wiki") }), false), true, "the hand on the composer, a key that goes elsewhere");
  assert.equal(A.comesUp(move({ from: at("new"), to: at("thread", { id: "t" }) }), false), true, "a thread opened from the sidebar meanwhile");
  assert.equal(A.comesUp(move({ from: at("thread", { id: "a" }), to: at("thread", { id: "b" }) }), false), true);
});

test("route: whoever hears a move hears whether the finger or the browser carried it", () => {
  const r = src("route.ts");
  assert.match(r, /type NavListener = \(dir: NavDir, from: Place, to: Place, behind: Place \| null, carried: boolean\) => void;/);
  assert.match(r, /fn\(dir, from, to, behind, swiped \|\| drawn\);/);
});

test("a screen is whole in a tenth of a second and still well before the next press; the mark is no slower than a choice's fill", () => {
  assert.ok(M.VIEW_MS.seen <= 120 && M.VIEW_MS.still < 160, JSON.stringify(M.VIEW_MS));
  assert.ok(M.VIEW_FROM >= 0.5, "never near an empty page");
  assert.ok(M.MARK_MS <= M.GLIDE_MS);
  assert.ok(N.SETTLE_PX.pane <= 4 && N.SETTLE_PX.phone <= 8, "a settle, never a slide");
});

test("the styles: the mark is under the words and takes no press; its row stands aside; the rail's bar is said once for both", () => {
  const css = bare(src("design/motion.css"));
  const rule = (sel) => new RegExp(`(?:^|\\})\\s*${sel.replace(/[[\]().:*]/g, "\\$&")} \\{([^}]*)\\}`).exec(css)?.[1] ?? assert.fail(`no rule: ${sel}`);
  assert.match(rule("[data-u-mark]"), /position: absolute;[\s\S]*z-index: -1;[\s\S]*pointer-events: none;/);
  assert.match(rule("[data-u-marking]"), /isolation: isolate;/);
  assert.match(rule("[data-u-marked]"), /background-color: transparent !important;/);
  assert.match(rule(":is(.row, .rail > button)[data-u-marked]::before"), /opacity: 0 !important;/, "a row's own layer, the rail's bar; never a hairline another list draws there");
  const app = src("design/app.css");
  assert.equal((app.match(/\.rail>:is\(button\[aria-current\]:not\(\.dpb\),\[data-u-mark=mark\]\)::before\{/g) ?? []).length, 2, "a desktop's, and a phone's row across");
  assert.doesNotMatch(app, /\.rail>button\[aria-current\]:not\(\.dpb\)::before\{/);
});

test("the dock: the place open wears a pill, one flat tone step, no edge and no shade; the Health dot's ring takes its colour", () => {
  const css = bare(src("shell/dock.css"));
  const pill = /\.u-dock-b\[aria-current="page"\] \{([^}]*)\}/.exec(css)[1];
  assert.match(pill, /background-color: var\(--u-step\);/);
  assert.doesNotMatch(pill, /border|shadow/);
  const tab = /\.u-dock-b \{([^}]*)\}/.exec(css)[1];
  assert.match(tab, /background-clip: content-box;/);
  // The fill is cut by the tab's corners less its padding, each way by its own: round only where the two come out the same.
  const [pad, across, down] = [/padding: (\d+)px 0;/, /border-radius: (\d+)px \//, /border-radius: \d+px \/ (\d+)px;/].map((re) => Number(re.exec(tab)?.[1]));
  assert.deepEqual([across, down - pad, 56 - 2 * pad], [22, 22, 44], "44px of the dock's 56, its ends half circles: a capsule, as the mark is");
  assert.match(css, /\.u-dock-b\[aria-current="page"\] > \.u-dock-dot \{\s*border-color: var\(--u-step\);/);
});

test("the styles: a row's actions stand on nothing while the mark goes under them, with no transition of their own; a letter tile and the Health dot's ring go between their tones", () => {
  const css = bare(src("design/motion.css"));
  // Any rule for them says their ground alone: a transition here would outweigh a swiped row's tray (settle-touch.css).
  const on = [...css.matchAll(/([^{}]*\.ra)\s*\{([^}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body.trim()]);
  assert.deepEqual(on, [['li.trw:is(:hover, :focus-within) > .row[data-u-marked="plate"] ~ .ra', "background: none !important;"]]);
  // The mask fades as the plate does: the same 12px, from the same place.
  assert.match(css, /mask-image: linear-gradient\(var\(--_side\), transparent var\(--_plate\), #000 calc\(var\(--_plate\) \+ 12px\)\), linear-gradient\(#000, #000\), radial-gradient\(circle at var\(--_end\) top, transparent calc\(var\(--_r\) - 0\.5px\), #000 calc\(var\(--_r\) \+ 0\.5px\)\), linear-gradient\(#000, #000\);/);
  // As far down as the plate reaches, and whole below it: a name's second line runs on under the actions, and shows beside
  // the plate's own round corner (half its height, where it begins). All beside the plate is one whole layer: no line
  // where two of them meet.
  assert.match(css, /mask-size: 100% var\(--_plate-h\), 100% calc\(100% - var\(--_plate-h\)\), var\(--_r\) var\(--_r\), 100% 100%;\s*mask-position: 0 0, 0 100%, var\(--_end\) calc\(var\(--_plate\) \+ 12px - var\(--_r\)\) top var\(--_r\), var\(--_end\) calc\(var\(--_plate\) \+ 12px\) top 0;\s*mask-repeat: no-repeat;/);
  assert.match(src("design/settle-touch.css"), /li\.trw:not\(\[data-sw\]\)>\.ra\{background:linear-gradient\(90deg,transparent,var\(--row-tone\) 12px\)\}/);
  assert.equal(M.PLATE_FADE, 12);
  assert.match(src("design/settle-touch.css"), /\.bd li:is\(\[data-sw=open\],\[data-sw=close\]\)>\.ra\.ra\{transition:transform \.22s cubic-bezier\(\.16,1,\.3,1\),clip-path \.22s cubic-bezier\(\.16,1,\.3,1\)\}/, "the tray's own slide");
  assert.match(css, /\.rail > button \.pic\.ltr \{\s*transition: background-color 140ms linear;/);
  assert.match(css, /\.u-dock-b > \.u-dock-dot \{\s*transition: border-color 140ms linear;/);
});

// ------------------------------------------------------------------------------------------------ N9d, Review 2

test("Minor 1: only the member's own words grow from the composer, never a contact's handed to the turn while they type", () => {
  assert.match(src("thread/Thread.tsx"), /if \(bubble && pDictatable\(\)\) arriveSent\(bubble, p\(\)\.id, p\(\)\.at\);/);
});

test("Minor 2: an arrow pressed on one radio lands the mark of the one it chooses, in the same group alone", async () => {
  const [E, H] = await loadMany(["kit/motion", "platform/haptics"]);
  const was = ["Element", "MutationObserver", "window"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  let told;
  const played = [];
  const on = {};
  class Element {
    constructor(over = {}) {
      Object.assign(this, { isConnected: true, dataset: {}, matches: () => false, querySelector: () => null, closest: () => null, contains: (o) => o === this }, over);
    }
  }
  globalThis.Element = Element;
  globalThis.window = { matchMedia: () => ({ matches: false }) };
  globalThis.MutationObserver = class {
    constructor(f) {
      told = f;
    }
    observe() {}
    disconnect() {}
  };
  H.setHaptics({ bridge: null, now: () => 0, record: [] });
  const stop = E.startMotion({ documentElement: { dataset: {} }, addEventListener: (t, f) => (on[t] = f), removeEventListener() {} });
  try {
    const radio = (name, group) => {
      const svg = { animate: (k, o) => (played.push(name), { cancel() {} }) };
      const el = new Element({
        matches: (s) => s === "[role=radio]" || s.includes("[role=radio],"),
        getAttribute: (a) => ({ role: "radio", "aria-checked": "true" })[a] ?? null,
        querySelector: () => svg,
        closest: (s) => (s === "[role=radiogroup]" ? group : s.includes("[role=radio],") ? el : null),
      });
      group.kids.push(el);
      return el;
    };
    const group = () => {
      const g = new Element({ kids: [] });
      g.contains = (o) => o === g || g.kids.includes(o);
      return g;
    };
    const [lines, others] = [group(), group()];
    const [a, b, c] = [radio("a", lines), radio("b", lines), radio("c", others)];
    const picked = (el) => told([{ target: el, attributeName: "aria-checked", oldValue: "false" }]);
    on.keydown({ target: a, isComposing: false });
    picked(b);
    assert.deepEqual(played, ["b"], "the key was pressed on the one it left");
    picked(c);
    assert.deepEqual(played, ["b"], "another group's, changed by itself, stands");
  } finally {
    stop();
    H.resetHaptics();
    for (const [k, d] of was) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
  }
});

test("Minor 3: Connection's and the relay's switches are the kit's, with its knob", () => {
  for (const f of ["settings/Places.tsx", "settings/Devices.tsx"]) {
    const s = src(f);
    assert.doesNotMatch(s, /class="sw"/, f);
    for (const [, inner] of s.matchAll(/<Toggle class="u-switch"[\s\S]*?\}>([\s\S]*?)<\/Toggle>/g)) assert.match(inner, /^\s*<i \/>\s*$/, f);
  }
  assert.equal((src("settings/Places.tsx").match(/<Toggle class="u-switch"/g) ?? []).length, 3, "LAN, Tailscale, a link for more than one screen");
});

test("Minor 4: no segmented control holds native radios any more, and nothing is kept for one", () => {
  const e = src("kit/motion.ts");
  assert.doesNotMatch(e, /input:checked|\bface\b/);
  assert.doesNotMatch(bare(src("design/motion.css")), /\.seg input|input:checked \+ span/);
});
