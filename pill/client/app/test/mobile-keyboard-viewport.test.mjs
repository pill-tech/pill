// The keyboard and the shell (shell/viewport.ts, shell/scrollWithin.ts; waves/active #18443), with no page: the
// viewports, the root, the focus and the foot stood in by hand, the engine loaded fresh for each case.
//
// - the five environments of the spec's table (3.1): a desktop writes nothing and reads no layout; iOS with the visual
//   viewport at the top and slid 200px down; Android, whose window shrinks with the keyboard (`resizes-content`: no
//   `--kb` added over it); the native app's own keyboard height;
// - a focus whose resize never comes (iOS, a `contenteditable`) is measured again as the keyboard settles;
// - the focus moving from one field to the next never takes the heights off (no full-height flash), and a field let go
//   with the viewport still short (iOS saying nothing) is put right once it has said nothing new for 350ms, counted
//   from the first frame drawn after the let-go (a let-go that restyles a large page holds the thread past 350ms);
// - a field inside an editor (`isContentEditable`), or behind a shadow root, is a field;
// - a jump slides the foot (WAAPI `translate`, 250ms, iOS's curve) from where it stood; a member asking for less motion, and the
//   keyboard's own frames (Android), are followed with no slide;
// - a thread read to its end stays at its end as the shell shrinks;
// - `ensureFieldVisible` brings a field above the keyboard and a pinned foot, and leaves one in sight where it is;
// - the model picker's host is slid by the shell where its library sees no keys (Safari going down; an iOS home-screen
//   app both ways), never where the library slides it itself (#18443 Review 2 P2-1);
// - a field brought into sight while a slide still runs reads the pinned bar where it comes to rest (Review 2 M3);
// - #22178: a pan (`offsetTop` alone) just before the keyboard's jump never makes it a frame; the native keyboard is
//   measured at once (no frame's wait) and slid for as long as it says (0ms: not slid); the Desk and the background
//   group over the composer slide with it, by its own distance, both ways.
// - Wave C2 (waves/active #34672): the Android app's keys over a web view kept at full height (`adjustNothing`): the
//   bridge's `{ height, duration }` alone moves the shell (`--kb`, `--app-h`, `data-u-kb`), slid for the keys' own
//   length both ways, the visual viewport never moving; going, the hold over a stale viewport lets go at once; a field
//   in a pane (a sheet's) is brought above the keys for their length; Android 8-10's resized window still says 0; and
//   (Review 1 P2-1) a window made shorter at the same width still believes the bridge, up and down.
// - waves/active #59804: a page left taller than its window with no keyboard (a home-screen app on an iPad come back to,
//   turned, resized): the shell is clamped to what can be seen by `--app-h` alone, taken off once the page catches up;
//   told from the keyboard both ways; a stale pan put back once; never clamped to the keys' height iOS still reports, nor
//   on a phone whose page fills its screen.
// - waves/active #80069: Safari 27.3 grows a home-screen app's window, page and visual viewport past the screen as a field
//   takes the focus with a hardware keyboard: never the height at rest, never read as the keys, the shell on the screen;
//   a window that can truly be taller than the screen said (a desktop's, a page zoomed out, one beside it) is left alone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

/** A root that keeps its inline style and data as a page's does, counting writes and layout reads. */
function rootEl(win) {
  const props = new Map();
  const log = [];
  const r = { writes: 0, layoutReads: 0, log };
  r.style = {
    getPropertyValue: (n) => props.get(n) ?? "",
    setProperty: (n, v) => (r.writes++, log.push([n, v]), props.set(n, v)),
    removeProperty: (n) => (r.writes++, log.push([n, null]), props.delete(n)),
  };
  const data = {};
  r.dataset = new Proxy(data, {
    set: (t, k, v) => ((r.writes++, log.push([`data-${String(k)}`, v]), (t[k] = v)), true),
    deleteProperty: (t, k) => (k in t && (r.writes++, log.push([`data-${String(k)}`, null])), delete t[k]),
  });
  r.hasAttribute = (a) => (a === "data-u-kb" && "uKb" in data) || (a === "data-u-kb-bar" && "uKbBar" in data);
  Object.defineProperty(r, "clientHeight", { get: () => (r.layoutReads++, win.layoutH ?? win.innerHeight) });
  // Safari's pan under the keys (`win.pan`) moves the page and all that is fixed in it up from the window's top.
  r.getBoundingClientRect = () => ({ top: -win.pan, bottom: r.clientHeight - win.pan, height: r.clientHeight });
  return r;
}

/**
 * An element that stands at the foot of the shell, `above` px over its foot (a part stacked on the composer): its top
 * follows `--app-h` (and `--vv-top`), as the CSS has it.
 */
function footEl(root, win, height = 80, above = 0) {
  return animated({
    matches: () => false,
    closest: () => null,
    box() {
      const appH = parseFloat(root.style.getPropertyValue("--app-h")) || win.innerHeight;
      const top = (parseFloat(root.style.getPropertyValue("--vv-top")) || 0) + appH - height - above;
      return { top, bottom: top + height, height, left: 0, right: 390, width: 390 };
    },
  });
}

/**
 * `el` given WAAPI as a browser has it: `animate()` keeps each animation, and its box (`getBoundingClientRect`) is
 * where it is laid out (`box()`) moved by what its running `translate` slides still add (`progress` 0 at the start,
 * 1 at the end).
 */
function animated(el) {
  const anims = [];
  const shift = (a) => parseFloat(String(a.frames[0].translate).split(" ")[1]) * (1 - a.progress);
  return Object.assign(el, {
    anims,
    getAnimations: () => anims.filter((a) => a.playState === "running"),
    getBoundingClientRect() {
      const b = el.box();
      const dy = anims.filter((a) => a.playState === "running").reduce((n, a) => n + shift(a), 0);
      return { ...b, top: b.top + dy, bottom: b.bottom + dy };
    },
    animate(frames, opts) {
      const a = {
        frames,
        opts,
        id: "",
        progress: 0,
        playState: "running",
        cancel() {
          this.playState = "idle";
        },
        // Played to its end at once (`Animation.finish`): it draws nothing more.
        finish() {
          this.playState = "finished";
          this.progress = 1;
        },
        // WAAPI's own clock: `progress` as the time into the slide's duration.
        get currentTime() {
          return this.progress * opts.duration;
        },
        set currentTime(t) {
          this.progress = t / opts.duration;
        },
      };
      anims.push(a);
      return a;
    },
    addEventListener: () => undefined,
  });
}

/** A part of the thread's foot, by its class, as the engine asks for it: of the thread on screen, one kept out of sight left
 *  out or not. */
const isFoot = (name) => (sel) => sel === `.app.r27 > .th > .${name}` || sel === `.app.r27 > .th:not([data-parked]) > .${name}`;

/** A transcript 2000px long under a 50px head, as tall as the shell less 150px of head and composer (`height()`). */
function msgsEl(scrollTop, height) {
  const m = animated({ scrollHeight: 2000, scrollTop, box: () => ({ top: 50, bottom: 50 + m.clientHeight, height: m.clientHeight }) });
  Object.defineProperty(m, "clientHeight", { get: height });
  return m;
}

/**
 * A page of `innerHeight` (and a layout viewport of `layoutH`), its visual viewport `vv`, the focus on `active`;
 * `native`: the native app's keyboard bridge (its listener is kept to call): `true` the iOS app's, `"android"` the
 * Android app's. The engine is loaded fresh and started.
 */
let stopLast = null;
async function page({ innerHeight = 844, innerWidth = 390, touch = true, reduce = false, native = false, foot = [], countSeen = false, screen = null } = {}) {
  // The engine before this one is stopped (its listeners off, its timers cleared) before this page takes the globals.
  stopLast?.();
  const win = { innerHeight, innerWidth, layoutH: undefined, pan: 0, scrollX: 0, scrollY: 0, scrolled: 0 };
  const root = rootEl(win);
  const listeners = new Map();
  const on = (type, fn) => listeners.set(type, [...(listeners.get(type) ?? []), fn]);
  const off = (type, fn) => listeners.set(type, (listeners.get(type) ?? []).filter((f) => f !== fn));
  const fire = (type) => (listeners.get(type) ?? []).forEach((f) => f(new Event(type)));
  const vvListeners = new Map();
  const vv = {
    height: innerHeight,
    offsetTop: 0,
    scale: 1,
    addEventListener: (type, fn) => vvListeners.set(type, [...(vvListeners.get(type) ?? []), fn]),
    removeEventListener: (type, fn) => vvListeners.set(type, (vvListeners.get(type) ?? []).filter((f) => f !== fn)),
  };
  // As `design/app.css` lays the page out: `body` in the root (never taller than it), what is `fixed` in an area of its
  // own, which WebKit can leave at another height (`win.fixedH`; the root's when not said).
  const rootH = () => win.layoutH ?? win.innerHeight;
  const marks = [];
  const body = {
    matches: () => false,
    closest: () => null,
    getBoundingClientRect: () => {
      const top = parseFloat(root.style.getPropertyValue("--vv-top")) || 0;
      return { top, bottom: rootH(), height: rootH() - top };
    },
    append: (el) => void marks.push(el),
  };
  const createElement = () => {
    const el = {
      style: { cssText: "" },
      setAttribute: () => undefined,
      remove: () => void marks.splice(marks.indexOf(el), 1),
      getBoundingClientRect() {
        assert.ok(marks.includes(el), "measured in the page");
        const said = Object.fromEntries(el.style.cssText.split(";").map((d) => d.split(":")));
        assert.deepEqual([said.position, said.bottom, said.width, said.height], ["fixed", "0", "0", "0"], "of no size, fixed to the foot");
        const foot = (win.fixedH ?? rootH()) - win.pan;
        return { top: foot, bottom: foot, height: 0 };
      },
    };
    return el;
  };
  win.visualViewport = vv;
  win.scrollTo = () => ((win.scrolled++, (win.scrollX = 0)), (win.scrollY = 0));
  win.addEventListener = on;
  win.removeEventListener = off;
  // Each foot: the composer's 80px at the shell's foot, or `{ height, above }` stacked over it.
  const feet = foot.map((f) => (typeof f === "object" ? footEl(root, win, f.height, f.above) : footEl(root, win)));
  const doc = {
    documentElement: root,
    body,
    createElement,
    activeElement: body,
    visibilityState: "visible",
    addEventListener: on,
    removeEventListener: off,
    msgs: null,
    /** The model picker's sheets (`picker()`), each inside its host. */
    pickers: [],
    querySelector: (sel) => (sel.includes(".msgs") ? doc.msgs : null),
    footSelector: "",
    querySelectorAll: (sel) => (sel.includes(".u-mp") ? doc.pickers : ((doc.footSelector = sel), feet)),
    getAnimations: () => [...feet, ...doc.pickers.map((m) => m.parentElement), doc.msgs].filter(Boolean).flatMap((e) => e.getAnimations()),
  };
  let frames = new Map();
  let frameId = 0;
  globalThis.window = win;
  globalThis.document = doc;
  globalThis.requestAnimationFrame = (f) => (frames.set(++frameId, f), frameId);
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  globalThis.matchMedia = (q) => ({ matches: reduce && q.includes("reduce") });
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { maxTouchPoints: touch ? 5 : 0 } });
  // `screen`: `[width, height]` as iOS says it, upright whichever way it is held; none unless a case is about it.
  if (screen) Object.defineProperty(globalThis, "screen", { configurable: true, value: { width: screen[0], height: screen[1], orientation: screen[2] && { type: screen[2] } } });
  else delete globalThis.screen;
  let inset = null;
  const platform = native
    ? `const getPlatform = () => ({ kind: ${J(native === "android" ? "android" : "ios")}, keyboard: { onInset: (fn) => ((globalThis.__inset = fn), () => {}) } });`
    : `const getPlatform = () => ({ kind: "web" });`;
  // `countSeen`: each field brought into sight counted on `globalThis.__seen` (scrollWithin.ts stood in).
  globalThis.__seen = 0;
  const seenStub = countSeen
    ? { "./scrollWithin": "const ensureFieldVisible = (f, o) => { globalThis.__seen++; globalThis.__seenOpts = o; }; const cancelFieldScroll = () => {};" }
    : {};
  const mod = await load("shell/viewport", { "./dock": "const KEYBOARD_UP_PX = 80;", "../platform": platform, ...seenStub });
  stopLast = mod.startViewport();
  if (native) inset = globalThis.__inset;
  let clock = 0;
  const frame = () => {
    for (let i = 0; i < 4 && frames.size; i++) {
      const now = [...frames.values()];
      frames = new Map();
      // Each frame a second on (a field's pane eased over its keys' slide is there by the next frame but one).
      clock += 1000;
      for (const f of now) f(clock);
    }
  };
  frame();
  /** One frame's round alone: what a resize observer made in it is called after (`tick`, then the observer, then `frame`). */
  const tick = () => {
    const now = [...frames.values()];
    frames = new Map();
    clock += 1000;
    for (const f of now) f(clock);
  };
  const field = (more = {}) => ({ matches: () => true, closest: () => null, parentElement: null, ...more });
  /**
   * The model picker's phone sheet (400px tall) in its host (the library's `[popover]`), under the library's `driver`
   * (`data-driver`; none said: the scroll-snap one). The library writes its own reading on the host (`lib.inset`, with
   * `data-keyboard` while it is over 0, or while keys are up at all, `lib.marked`, as ui-sdk's beta.26 does); with
   * `data-u-kb` (or `data-u-kb-bar`) on the root, a host it does not mark or reads 0 for, or any under the native app's
   * keys or bar (`native`), reads the shell's `--kb` instead (kit/model-picker.css, app.css).
   * The sheet stands on what the host reads, moved by any slide on the host; `height` its height for where its foot is
   * laid out (400px whatever it is; a clamped sheet's: what the keys leave it).
   */
  const picker = ({ driver = "scroll-snap", height = () => 400 } = {}) => {
    const lib = { inset: 0, marked: false };
    const host = animated({
      matches: (sel) => sel === "[popover]",
      hasAttribute: (a) => a === "data-keyboard" && (lib.marked || lib.inset > 0),
      style: { getPropertyValue: (n) => (n === "--keyboard-inset" ? `${lib.inset}px` : "") },
      box: () => ({ top: 0, bottom: win.layoutH ?? 844, height: win.layoutH ?? 844 }),
    });
    const native = () => root.dataset.uKb === "native" || root.dataset.uKbBar === "native";
    const shells = () => (root.hasAttribute("data-u-kb") || root.hasAttribute("data-u-kb-bar")) && (lib.inset === 0 || native());
    const reads = () => (shells() ? parseFloat(root.style.getPropertyValue("--kb")) || 0 : lib.inset);
    const sheet = animated({
      parentElement: host,
      getAttribute: (a) => (a === "data-driver" ? driver : null),
      box() {
        const foot = (win.layoutH ?? win.innerHeight) - reads();
        const h = height(foot);
        const bottom = foot + (host.getBoundingClientRect().top - host.box().top);
        return { top: bottom - h, bottom, height: h };
      },
    });
    doc.pickers.push(sheet);
    // The host's computed inset: the shell's `--kb` on a host of the shell's, else the library's own.
    const computed = globalThis.getComputedStyle;
    globalThis.getComputedStyle = (el) => (el === host ? { getPropertyValue: (n) => (n === "--keyboard-inset" ? `${reads()}px` : "") } : computed?.(el));
    return { lib, host, sheet };
  };
  return {
    win,
    vv,
    root,
    doc,
    marks,
    feet,
    frame,
    tick,
    mod,
    field,
    picker,
    inset: (h, meta) => inset(h, meta),
    pending: () => frames.size,
    prop: (n) => root.style.getPropertyValue(n),
    kb: () => root.hasAttribute("data-u-kb"),
    focus(el) {
      doc.activeElement = el;
      fire("focusin");
    },
    blur() {
      doc.activeElement = body;
      fire("focusout");
    },
    /** An event on the window or the document (the harness keeps one list for both). */
    fire,
    resize() {
      for (const f of vvListeners.get("resize") ?? []) f(new Event("resize"));
    },
    /** The visual viewport moved (`offsetTop`), said with its scroll. */
    panned() {
      for (const f of vvListeners.get("scroll") ?? []) f(new Event("scroll"));
    },
  };
}

test("a desktop: a focus into a field and out of it writes nothing and reads no layout", async () => {
  const p = await page({ innerHeight: 900, innerWidth: 1440, touch: false });
  const w = p.root.writes;
  const l = p.root.layoutReads;
  for (let i = 0; i < 3; i++) {
    p.focus(p.field());
    p.frame();
    p.blur();
    await sleep(470);
    p.frame();
  }
  assert.equal(p.root.writes - w, 0, "nothing written on the root");
  assert.equal(p.root.layoutReads - l, 0, "no layout read");
  assert.equal(p.prop("--app-h"), "");
});

test("iOS, the visual viewport at the top: the shell is what the keyboard leaves, the foot lifted by what it covers", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--kb"), "336px");
  assert.equal(p.prop("--vv-top"), "", "no --vv-top at the top");
  assert.ok(p.kb(), "data-u-kb");
});

test("iOS, the visual viewport slid 200px down: --vv-top follows it and --kb is what is left under it", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.vv.offsetTop = 200;
  p.win.scrollY = 0;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--vv-top"), "200px");
  assert.equal(p.prop("--kb"), "136px", "844 - (200 + 508)");
  assert.ok(p.kb());
  assert.equal(p.win.scrolled, 0, "the document at its top is never scrolled to its top again");
  // The viewport back at the top: --vv-top taken off.
  p.vv.offsetTop = 0;
  p.resize();
  p.frame();
  assert.equal(p.prop("--vv-top"), "");
  assert.equal(p.prop("--kb"), "336px");
});

test("Android (resizes-content): the window shrinks with the keyboard, so the keyboard is up with no --kb over it", async () => {
  const p = await page();
  p.focus(p.field());
  p.win.innerHeight = 508;
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(p.kb(), "the keyboard is up: the window is 336px short of its height at rest");
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--kb"), "0px", "never lifted a second time over the resized window");
  // The keyboard away (the back button, the field keeps the focus): the window whole again, everything taken off.
  p.win.innerHeight = 844;
  p.vv.height = 844;
  p.resize();
  p.frame();
  assert.ok(!p.kb());
  assert.equal(p.prop("--app-h"), "");
  assert.equal(p.prop("--kb"), "");
});

test("a desktop window made shorter with a field focused is no keyboard (no touch screen)", async () => {
  const p = await page({ innerHeight: 900, innerWidth: 1440, touch: false });
  p.focus(p.field());
  p.win.innerHeight = 600;
  p.vv.height = 600;
  p.resize();
  p.frame();
  assert.ok(!p.kb());
  assert.equal(p.prop("--app-h"), "");
});

test("the native app: its keyboard over a web view it does not resize counts, the visual viewport unchanged", async () => {
  const p = await page({ native: true });
  p.focus(p.field());
  p.frame();
  assert.ok(!p.kb(), "a field with no keyboard yet");
  p.inset(336);
  p.frame();
  assert.ok(p.kb());
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--kb"), "336px");
  p.inset(0);
  p.frame();
  assert.ok(!p.kb());
  assert.equal(p.prop("--app-h"), "");
});

test("a focus whose resize never comes (iOS, a contenteditable): measured again as the keyboard settles", async () => {
  const p = await page();
  p.focus(p.field());
  p.frame();
  assert.equal(p.prop("--app-h"), "", "the keyboard not up yet");
  // The keyboard comes up with no resize said.
  p.vv.height = 508;
  await sleep(330);
  p.frame();
  assert.equal(p.prop("--app-h"), "508px", "the 300ms check found it");
  assert.ok(p.kb());
});

test("the focus moving from field A to field B never takes the heights off: no full-height flash", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  const from = p.root.log.length;
  p.blur();
  // iOS: a resize in between, the keyboard still up.
  p.resize();
  p.frame();
  await sleep(100);
  p.frame();
  p.focus(p.field());
  p.frame();
  await sleep(600);
  p.frame();
  const off = p.root.log.slice(from).filter(([n, v]) => v === null);
  assert.deepEqual(off, [], "nothing taken off between the two fields");
  assert.equal(p.prop("--app-h"), "508px");
});

test("a field let go whose own restyle holds the page past 350ms: the keys kept 350ms from the first frame drawn, not from the focusout", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  // Let go, and no frame drawn for 400ms (a workbook behind its Notes restyled as its field lets go): the checks that
  // ran meanwhile have only asked for a frame.
  p.blur();
  await sleep(400);
  p.frame();
  assert.equal(p.prop("--app-h"), "508px", "the first frame anyone sees still has the keys");
  assert.ok(p.kb());
  await sleep(150);
  p.frame();
  assert.equal(p.prop("--app-h"), "508px", "and the frames after it, while the keyboard may still be going");
  await sleep(350);
  p.frame();
  assert.equal(p.prop("--app-h"), "", "taken off once stale, counted from that frame");
  assert.ok(!p.kb());
});

test("a field let go twice where the page has no cancelAnimationFrame (a test's stand-in): no ReferenceError", async () => {
  const p = await page();
  const caf = globalThis.cancelAnimationFrame;
  delete globalThis.cancelAnimationFrame;
  try {
    p.focus(p.field());
    p.vv.height = 508;
    p.resize();
    p.frame();
    // The first let-go's frame still asked for when the second comes.
    p.blur();
    p.focus(p.field());
    assert.doesNotThrow(() => p.blur());
    p.frame();
    assert.equal(p.prop("--app-h"), "508px", "kept while the keyboard may still be going");
  } finally {
    globalThis.cancelAnimationFrame = caf;
  }
});

test("a field let go with nothing of the keyboard's on the root (a desktop, a whole viewport): its first frame arms no stale check", async () => {
  for (const opts of [{ innerHeight: 900, innerWidth: 1440, touch: false }, {}]) {
    const p = await page(opts);
    p.focus(p.field());
    p.frame();
    assert.equal(p.prop("--app-h"), "");
    p.blur();
    const set = globalThis.setTimeout;
    const armed = [];
    globalThis.setTimeout = (fn, ms, ...rest) => (armed.push(ms), set(fn, ms, ...rest));
    try {
      p.frame();
    } finally {
      globalThis.setTimeout = set;
    }
    assert.deepEqual(armed, [], `${opts.touch === false ? "desktop" : "phone"}: no measure to come back to`);
    await sleep(470);
    p.frame();
    assert.equal(p.prop("--app-h"), "");
    assert.ok(!p.kb());
  }
});

test("a field let go with the visual viewport still short (iOS saying nothing): taken off once stale, at once when whole", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  p.blur();
  await sleep(100);
  p.frame();
  assert.equal(p.prop("--app-h"), "508px", "kept while the keyboard may still be going");
  await sleep(400);
  p.frame();
  assert.equal(p.prop("--app-h"), "", "taken off once nothing new was said for 350ms");
  assert.ok(!p.kb());

  p.focus(p.field());
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "", "the viewport whole again: at once");
});

test("a block inside an editor (isContentEditable) and a field behind a shadow root are fields", async () => {
  const p = await page();
  p.vv.height = 508;
  p.focus({ isContentEditable: true, matches: () => false, closest: () => null, parentElement: null });
  p.frame();
  assert.ok(p.kb(), "a contenteditable's descendant");
  assert.equal(p.mod.activeField()?.isContentEditable, true);
  const inner = p.field();
  p.doc.activeElement = { matches: () => false, closest: () => null, shadowRoot: { activeElement: inner } };
  assert.equal(p.mod.activeField(), inner, "the focused field inside the shadow root");
  p.doc.activeElement = { matches: () => false, closest: () => null, isContentEditable: false };
  assert.equal(p.mod.activeField(), null, "a button is no field");
});

test("a jump slides the foot from where it stood: WAAPI translate, 250ms, iOS's curve, nothing left at rest", async () => {
  const p = await page({ foot: [1] });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(cmp.anims.length, 1, "one slide");
  const [a] = cmp.anims;
  assert.deepEqual(a.frames, [{ translate: "0 336px" }, { translate: "0 0" }]);
  assert.equal(a.opts.duration, 250);
  assert.equal(a.opts.easing, "cubic-bezier(0.38, 0.7, 0.125, 1)");
  assert.equal(a.id, "pill-kb");
  // Ended: nothing of it is left on the part.
  a.progress = 1;
  a.playState = "finished";
  assert.equal(cmp.getBoundingClientRect().top, 508 - 80);
  // Away again: slid down from where it stood.
  await sleep(60);
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  assert.equal(cmp.anims.length, 2);
  assert.deepEqual(cmp.anims[1].frames[0], { translate: "0 -336px" });
});

test("the slides of one jump keep one clock: one the browser starts a frame early waits for the rest, one stopped is left alone", async () => {
  // The composer, the line on it and the Desk, whose slide the browser is ready to start a frame before theirs.
  const p = await page({ foot: [1, { height: 36, above: 80 }, { height: 0, above: 116 }] });
  const ready = new Map();
  const hold = (el, startTime) => {
    const animate = el.animate;
    el.animate = function (...args) {
      const a = Object.assign(animate.apply(this, args), { startTime: null });
      a.ready = new Promise((go, stop) => ready.set(el, () => (a.playState === "running" ? ((a.startTime = startTime), go(a)) : stop(new Error("AbortError")))));
      return a;
    };
  };
  const [cmp, line, desk] = p.feet;
  line.matches = isFoot("th-foot");
  desk.matches = isFoot("desk");
  line.parentElement = desk.parentElement = { querySelector: (sel) => ({ ":scope > .cmp": cmp, ":scope > .th-foot": line })[sel] ?? null };
  for (const [el, at] of [[cmp, 1016.7], [line, 1016.7], [desk, 1000]]) hold(el, at);
  const starts = () => p.feet.map((el) => el.anims.at(-1).startTime);
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.deepEqual(starts(), [null, null, null], "none begun yet, none put on");
  for (const go of ready.values()) go();
  await sleep(0);
  assert.deepEqual(starts(), [1016.7, 1016.7, 1016.7], "all from where the last began: none leads, none skips ahead");

  for (const el of p.feet) el.anims.at(-1).playState = "finished";
  await sleep(60);
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  line.anims.at(-1).cancel();
  for (const go of ready.values()) go();
  await sleep(0);
  assert.deepEqual(starts(), [1016.7, null, 1016.7], "one stopped before it began stays stopped, the rest in step");
});

test("a slide re-targeted halfway (844 -> 508 -> 464) goes on from where the part is on screen: no jump", async () => {
  const p = await page({ foot: [1] });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  const [first] = cmp.anims;
  // Halfway through its slide: the composer stands 168px below where it is laid out.
  first.progress = 0.5;
  const onScreen = cmp.getBoundingClientRect().top;
  assert.equal(onScreen, 508 - 80 + 168);
  await sleep(60);
  // QuickType comes up: 44px more.
  p.vv.height = 464;
  p.resize();
  p.frame();
  assert.equal(first.playState, "idle", "the first slide stopped");
  assert.equal(cmp.anims.length, 2);
  const second = cmp.anims[1];
  assert.deepEqual(second.frames[0], { translate: "0 212px" }, "from where it was on screen");
  assert.equal(cmp.getBoundingClientRect().top, onScreen, "0px jump as the new slide starts");
});

test("a pan alone (offsetTop, the shell's height unchanged) moves the feet with the page, never slides them", async () => {
  const p = await page({ foot: [1] });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  cmp.anims[0].playState = "finished";
  await sleep(60);
  p.vv.offsetTop = 200;
  p.resize();
  p.frame();
  assert.equal(p.prop("--vv-top"), "200px");
  assert.equal(cmp.anims.length, 1, "no slide for a pan");
});

test("reduced motion, and the keyboard's own frames (Android), are followed with no slide", async () => {
  const r = await page({ foot: [1], reduce: true });
  r.doc.msgs = msgsEl(2000 - 694, () => (parseFloat(r.prop("--app-h")) || 844) - 150);
  r.focus(r.field());
  r.vv.height = 508;
  r.resize();
  r.frame();
  assert.equal(r.prop("--app-h"), "508px");
  assert.equal(r.feet[0].anims.length, 0, "no slide when less motion is asked for");
  assert.equal(r.doc.msgs.anims.length, 0, "nor of the transcript");

  const p = await page({ foot: [1] });
  p.focus(p.field());
  // Frame by frame, 16ms apart, 30px each: the keyboard's own animation.
  for (let h = 814; h >= 724; h -= 30) {
    p.win.innerHeight = h;
    p.vv.height = h;
    p.resize();
    p.frame();
    await sleep(16);
  }
  assert.equal(p.prop("--app-h"), "724px");
  assert.equal(p.feet[0].anims.length, 0, "small steps close together are never slid");
});

test("#22178: a pan (offsetTop alone) just before the keyboard's jump never makes the jump a frame: it still slides", async () => {
  // iOS Safari and the home-screen app: WebKit nudges the visual viewport as the field takes the focus, then the
  // keyboard's height lands within a frame or two.
  const p = await page({ foot: [1] });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.frame();
  p.vv.offsetTop = 2;
  p.resize();
  p.frame();
  p.vv.offsetTop = 0;
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(cmp.anims.length, 1, "the jump slid, the pan before it notwithstanding");
  assert.deepEqual(cmp.anims[0].frames[0], { translate: "0 336px" });

  // The native app: the pan, then the bridge's height at once.
  const n = await page({ foot: [1], native: true });
  n.focus(n.field());
  n.frame();
  n.vv.offsetTop = 2;
  n.resize();
  n.frame();
  n.vv.offsetTop = 0;
  n.inset(336, { duration: 250 });
  assert.equal(n.feet[0].anims.length, 1, "the native jump slid");
  assert.equal(n.feet[0].anims[0].opts.duration, 250);
});

test("#22178: the keyboard's own frames (Android, 20px every 16ms) are still followed with no slide", async () => {
  const p = await page({ foot: [1] });
  p.focus(p.field());
  for (let h = 824; h >= 724; h -= 20) {
    p.win.innerHeight = h;
    p.vv.height = h;
    p.resize();
    p.frame();
    await sleep(16);
  }
  assert.equal(p.prop("--app-h"), "724px");
  assert.equal(p.feet[0].anims.length, 0, "small steps close together are frames, never slid");
});

test("#22178: the native keyboard is measured at once, slid for as long as it says, and not at all when it says 0ms", async () => {
  const p = await page({ foot: [1], native: true });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.frame();
  // A resize already waits for the next frame: the bridge's height takes its place, measured now.
  p.resize();
  assert.equal(p.pending(), 1, "a measure queued for the next frame");
  p.inset(336, { duration: 250 });
  assert.equal(p.pending(), 0, "the queued measure cancelled: measured already");
  assert.equal(p.prop("--app-h"), "508px", "written with no frame's wait");
  assert.equal(cmp.anims.length, 1);
  assert.equal(cmp.anims[0].opts.duration, 250);
  assert.equal(cmp.anims[0].opts.easing, "cubic-bezier(0.38, 0.7, 0.125, 1)");
  cmp.anims[0].playState = "finished";
  // Down with no animation (a hardware keyboard, an interactive dismissal's end): at once, not slid.
  p.inset(0, { duration: 0 });
  assert.equal(p.prop("--app-h"), "", "taken off at once");
  assert.equal(cmp.anims.length, 1, "no slide for a 0ms keyboard");
  // Up again at the keyboard's own length; then a bridge that says no length (Android, an older app): 250ms.
  p.inset(336, { duration: 400 });
  assert.equal(cmp.anims.length, 2);
  assert.equal(cmp.anims[1].opts.duration, 400);
  cmp.anims[1].playState = "finished";
  p.inset(0);
  assert.equal(cmp.anims.length, 3);
  assert.equal(cmp.anims[2].opts.duration, 250, "SLIDE_MS when the bridge says nothing");
  assert.deepEqual(cmp.anims[2].frames[0], { translate: "0 -336px" });
  // The length was this change's alone: the next measure (a resize, no bridge) slides at 250ms.
  cmp.anims[2].playState = "finished";
  await sleep(60);
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(cmp.anims.at(-1).opts.duration, 250);
});

test("#22178: the Desk and the background group over the composer slide with it, by its distance, both ways", async () => {
  // The composer (80px at the foot), the background group (36px) on it, the Desk (Hive's intro, 120px) on that.
  const p = await page({ foot: [1, { height: 36, above: 80 }, { height: 120, above: 116 }] });
  const [cmp, tray, desk] = p.feet;
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  for (const sel of [".app.r27 > .th:not([data-parked]) > .desk", ".app.r27 > .th:not([data-parked]) > .th-foot", ".app.r27 > .th:not([data-parked]) > .cmp"]) {
    assert.ok(p.doc.footSelector.split(", ").includes(sel), `${sel} is a foot: ${p.doc.footSelector}`);
  }
  const gaps = () => [tray.getBoundingClientRect().bottom - cmp.getBoundingClientRect().top, desk.getBoundingClientRect().bottom - tray.getBoundingClientRect().top];
  for (const el of [cmp, tray, desk]) {
    assert.equal(el.anims.length, 1);
    assert.deepEqual(el.anims[0].frames[0], { translate: "0 336px" }, "up: one distance for the stack");
  }
  for (const progress of [0, 0.3, 0.7, 1]) {
    for (const el of [cmp, tray, desk]) el.anims[0].progress = progress;
    assert.deepEqual(gaps(), [0, 0], `rigid at ${progress}: nothing passes through another`);
  }
  for (const el of [cmp, tray, desk]) el.anims[0].playState = "finished";
  await sleep(60);
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  for (const el of [cmp, tray, desk]) {
    assert.equal(el.anims.length, 2);
    assert.deepEqual(el.anims[1].frames[0], { translate: "0 -336px" }, "down: one distance for the stack");
  }
  for (const progress of [0, 0.5, 1]) {
    for (const el of [cmp, tray, desk]) el.anims[1].progress = progress;
    assert.deepEqual(gaps(), [0, 0], `rigid going down at ${progress}`);
  }
});

for (const height of [0, 44])
  test(`the Desk slides with the composer both ways, ${height ? "a row of its own" : "flat, its fade and Jump to latest laid over the thread's foot"}, the background line under it given up over the keys or not`, async () => {
    for (const gives of [false, true]) {
      // The composer (80px), the background line on it (45px), given up over the keys (dictation.css `data-cite-fold`) or
      // not, and the Desk on what is there.
      const p = await page({ foot: [1, { height: 45, above: 80 }, { height, above: 125 }] });
      const [cmp, line, desk] = p.feet;
      const gone = () => gives && p.root.hasAttribute("data-u-kb");
      const [lineBox, deskBox] = [line.box, desk.box];
      line.box = () => (gone() ? { top: 0, bottom: 0, height: 0, left: 0, right: 0, width: 0 } : lineBox());
      desk.box = () => { const b = deskBox(), dy = gone() ? 45 : 0; return { ...b, top: b.top + dy, bottom: b.bottom + dy }; };
      line.matches = isFoot("th-foot");
      desk.matches = isFoot("desk");
      let composer = cmp;
      line.parentElement = desk.parentElement = { querySelector: (sel) => (sel === ":scope > .cmp" ? composer : sel === ":scope > .th-foot" ? line : null) };
      const stack = [cmp, line, desk];
      const keys = async (up) => {
        if (up) p.focus(p.field());
        else p.blur();
        p.vv.height = up ? 508 : 844;
        p.resize();
        p.frame();
        const slid = desk.getAnimations().map((a) => a.frames[0].translate);
        const off = [0, 0.3, 0.7, 1].map((progress) => {
          for (const el of stack) for (const a of el.getAnimations()) a.progress = progress;
          return desk.getBoundingClientRect().bottom - (gone() ? cmp : line).getBoundingClientRect().top;
        });
        for (const el of stack) for (const a of el.getAnimations()) a.playState = "finished";
        await sleep(60);
        return { slid, off };
      };
      const what = gives ? "the line given up" : "the line there";
      assert.deepEqual(await keys(true), { slid: ["0 336px"], off: [0, 0, 0, 0] }, `${what}: up on what it stands on all the way`);
      assert.deepEqual(await keys(false), { slid: ["0 -336px"], off: [0, 0, 0, 0] }, `${what}: down on it all the way, its fade never across the composer`);
      // A thread with no composer has nothing for a flat Desk to stand on: nothing slides for it.
      composer = null;
      if (!height) assert.deepEqual((await keys(true)).slid, [], `${what}: no composer, no slide`);
    }
  });

test("the Desk goes with an open Queued list, whose height the keys change, never with the composer under it", async () => {
  // The composer (80px), the open list on it (as tall as 34% of the shell, thread-unified.css) and the Desk on that.
  const p = await page({ foot: [1, 1, 1] });
  const [cmp, line, desk] = p.feet;
  const shell = () => parseFloat(p.prop("--app-h")) || 844;
  const box = (bottom, height) => ({ top: bottom - height, bottom, height, left: 0, right: 390, width: 390 });
  const list = () => Math.round(shell() * 0.34);
  line.box = () => box(shell() - 80, list());
  desk.box = () => box(shell() - 80 - list(), 0);
  line.matches = isFoot("th-foot");
  desk.matches = isFoot("desk");
  line.parentElement = desk.parentElement = { querySelector: (sel) => ({ ":scope > .cmp": cmp, ":scope > .th-foot": line })[sel] ?? null };
  for (const [up, composer, stack] of [[true, 336, 222], [false, -336, -222]]) {
    if (up) p.focus(p.field());
    else p.blur();
    p.vv.height = up ? 508 : 844;
    p.resize();
    p.frame();
    const by = (el) => el.getAnimations().map((a) => a.frames[0].translate);
    assert.deepEqual([by(cmp), by(line), by(desk)], [[`0 ${composer}px`], [`0 ${stack}px`], [`0 ${stack}px`]], up ? "up" : "down");
    for (const progress of [0, 0.3, 0.7, 1]) {
      for (const el of p.feet) for (const a of el.getAnimations()) a.progress = progress;
      assert.ok(Math.abs(desk.getBoundingClientRect().bottom - line.getBoundingClientRect().top) < 0.01, `on the list at ${progress}, ${up ? "up" : "down"}`);
    }
    for (const el of p.feet) for (const a of el.getAnimations()) a.playState = "finished";
    await sleep(60);
  }
});

test("a background line that had no room over the keys comes back on the composer as they go, never where it will be", async () => {
  // The composer (80px) and the line on it (45px), which gives up its room while a cite is written over a comment that
  // records (dictation.css `data-cite-fold`): undrawn with the keys up, laid out again by the write that takes them off.
  const p = await page({ foot: [1, { height: 45, above: 80 }] });
  const [cmp, line] = p.feet;
  let there = true;
  const box = line.box;
  line.box = () => (there && !p.root.hasAttribute("data-u-kb") ? box() : { top: 0, bottom: 0, height: 0, left: 0, right: 0, width: 0 });
  line.matches = isFoot("th-foot");
  line.parentElement = { querySelector: (sel) => (sel === ":scope > .cmp" ? cmp : null) };
  const keys = async (up) => {
    if (up) p.focus(p.field());
    else p.blur();
    p.vv.height = up ? 508 : 844;
    p.resize();
    p.frame();
    const ran = [cmp, line].map((el) => el.getAnimations().map((a) => a.frames[0].translate));
    const gaps = [0, 0.3, 0.7, 1].map((progress) => {
      for (const el of [cmp, line]) for (const a of el.getAnimations()) a.progress = progress;
      return line.getBoundingClientRect().bottom - cmp.getBoundingClientRect().top;
    });
    for (const el of [cmp, line]) for (const a of el.getAnimations()) a.playState = "finished";
    await sleep(60);
    return { ran, gaps };
  };
  assert.deepEqual((await keys(true)).ran, [["0 336px"], []], "the line is not drawn over the keys: nothing of it to slide");
  assert.deepEqual(await keys(false), { ran: [["0 -336px"], ["0 -336px"]], gaps: [0, 0, 0, 0] }, "down with the composer, on it all the way");
  // Nothing in the background by then: nothing slides for it.
  await keys(true);
  there = false;
  assert.deepEqual((await keys(false)).ran, [["0 -336px"], []], "no line, no slide");
});

test("#22178 addendum: what stands on the keys across the app is a foot, and the composer's field is at its foot", async () => {
  const p = await page({ foot: [1], countSeen: true });
  // A field in the thread's composer: never scrolled for, it stands at the shell's foot already. (A deliverable's Steer
  // bar was one too; it is gone, #38561.)
  p.focus(p.field({ closest: (sel) => (sel.includes(".th > .cmp") && !sel.includes(".dlv-steer-foot") ? {} : null) }));
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  const feet = p.doc.footSelector.split(", ");
  for (const sel of [
    ".hp.upop.pksh",
    ".akd",
    ".ab-dlg",
    ".pcf",
    ".pdr > .pdf",
    ".dlv[data-placement=mobile] > .dlv-body > .dlv-notes",
    ".dlv[data-placement=mobile] > .dlv-bottom",
    ".dlv[data-placement=mobile] > .dlv-foot",
    ".slm.cit",
    ".rvw .rvx > .rvc",
    ".rvw .rvx > .rvl",
    ".rvw .rvx > .rvft",
  ]) {
    assert.ok(feet.includes(sel), `${sel} is a foot: ${p.doc.footSelector}`);
  }
  // Nothing no screen draws on the phone: the board has no reply bar, a project's overview no phone layout.
  assert.ok(!feet.some((f) => f.includes(".bcm") || f.includes(".main.dk")), p.doc.footSelector);
  assert.equal(globalThis.__seen, 0, "a field in the composer is not scrolled for");
  // A field anywhere else is.
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  await sleep(60);
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(globalThis.__seen > 0, "a field in a pane is brought into sight");
});

test("#22178 P2-1: the native keyboard going is believed at once, for as long as it says, over WebKit's stale viewport", async () => {
  for (const [meta, slid] of [
    [{ duration: 0 }, null],
    [{ duration: 400 }, 400],
    [undefined, 250],
  ]) {
    const p = await page({ foot: [1], native: true });
    const [cmp] = p.feet;
    p.focus(p.field());
    p.frame();
    p.inset(336, { duration: 250 });
    // WebKit's own visible rect lands a beat after the bridge: the visual viewport shows the keys too.
    p.vv.height = 508;
    p.resize();
    p.frame();
    assert.equal(p.prop("--app-h"), "508px");
    for (const a of cmp.anims) a.playState = "finished";
    const n = cmp.anims.length;
    await sleep(60);
    // The keys go: the bridge says so first, WebKit's viewport still short.
    p.inset(0, meta);
    assert.equal(p.prop("--app-h"), "", `${J(meta)}: whole at once, with no frame's wait`);
    assert.ok(!p.kb(), `${J(meta)}: data-u-kb off`);
    if (slid === null) assert.equal(cmp.anims.length, n, "a 0ms keyboard is not slid");
    else {
      assert.equal(cmp.anims.length, n + 1, `${J(meta)}: slid down`);
      assert.equal(cmp.anims.at(-1).opts.duration, slid, `${J(meta)}: for as long as the keyboard says`);
      assert.deepEqual(cmp.anims.at(-1).frames[0], { translate: "0 -336px" });
    }
    // The stale viewport measured again, then WebKit's update: no bounce back up, and no second slide.
    p.resize();
    p.frame();
    assert.equal(p.prop("--app-h"), "", `${J(meta)}: a stale viewport never brings the keys back`);
    p.vv.height = 844;
    p.resize();
    p.frame();
    assert.equal(p.prop("--app-h"), "");
    assert.equal(cmp.anims.length, slid === null ? n : n + 1, `${J(meta)}: one slide down, not two`);
    // The web's own keyboard right after (a page that also runs in a browser): followed as before.
    await sleep(60);
    p.vv.height = 508;
    p.resize();
    p.frame();
    assert.equal(p.prop("--app-h"), "508px", `${J(meta)}: the hold is gone once the viewport was whole`);
  }
});

test("Wave C2: the Android app's keys over its full-height web view: the bridge moves the shell, slid for their length both ways", async () => {
  const p = await page({ foot: [1], native: "android" });
  const [cmp] = p.feet;
  p.focus(p.field());
  p.frame();
  assert.ok(!p.kb(), "a field with no keyboard yet");
  // onStart: where the keys are going (300px over the web view's foot) and how long they take.
  p.inset(300, { duration: 220 });
  assert.equal(p.prop("--kb"), "300px", "written at once, with no frame's wait");
  assert.equal(p.prop("--app-h"), "544px");
  assert.equal(p.prop("--vv-top"), "", "no pan: the shell starts at the window's top");
  assert.ok(p.kb(), "data-u-kb: the dock steps aside, --u-safe-b folds to 0");
  assert.equal(cmp.anims.length, 1, "the composer slid up");
  assert.equal(cmp.anims[0].opts.duration, 220, "for as long as the keys take");
  assert.equal(cmp.anims[0].opts.easing, "cubic-bezier(0.38, 0.7, 0.125, 1)");
  assert.deepEqual(cmp.anims[0].frames[0], { translate: "0 300px" });
  cmp.anims[0].playState = "finished";
  // onEnd: where they came to rest, unchanged (the plugin says nothing new), and the WebView's own layout passes after.
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "544px", "held while the keys are up");
  assert.equal(cmp.anims.length, 1, "no second slide");
  await sleep(60);
  // Back: the keys go, for their own length.
  p.inset(0, { duration: 200 });
  assert.equal(p.prop("--app-h"), "", "whole at once");
  assert.equal(p.prop("--kb"), "");
  assert.ok(!p.kb());
  assert.equal(cmp.anims.length, 2, "slid down");
  assert.equal(cmp.anims[1].opts.duration, 200);
  assert.deepEqual(cmp.anims[1].frames[0], { translate: "0 -300px" });
  cmp.anims[1].playState = "finished";
  // The visual viewport was whole as the keys went: nothing is held for a stale one, and a later measure brings
  // nothing back.
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "");
  assert.equal(cmp.anims.length, 2, "one slide down, not two");
  await sleep(60);
  p.vv.height = 544;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "544px", "the close hold already let go (nativeClosing settled with the viewport whole)");
});

test("Wave C2: the Android app's keys up again before they are down, and a field in a sheet brought above them", async () => {
  const p = await page({ foot: [1], native: "android", countSeen: true });
  const [cmp] = p.feet;
  // A field in a pane (a sheet's name, not the composer): brought above the keys for their own length.
  p.focus(p.field({ closest: () => null }));
  p.frame();
  p.inset(300, { duration: 220 });
  assert.equal(globalThis.__seenOpts?.duration, 220, "eased with the keys");
  assert.equal(globalThis.__seenOpts?.viewTop, 0);
  assert.equal(globalThis.__seenOpts?.viewBottom, 544, "above the keys' top");
  // Sent away and brought back before either motion ends (a hide's onStart, then a show's): each told with its length.
  p.inset(0, { duration: 200 });
  assert.equal(p.prop("--app-h"), "");
  p.inset(300, { duration: 220 });
  assert.equal(p.prop("--app-h"), "544px", "the hold of the hide never keeps the keys from coming back");
  assert.equal(cmp.anims.at(-1).opts.duration, 220);
  // A change that names no length (the plugin's fallback for an animation cancelled before it started): SLIDE_MS.
  for (const a of cmp.anims) a.playState = "finished";
  p.inset(0);
  assert.equal(cmp.anims.at(-1).opts.duration, 250, "SLIDE_MS");
});

test("Wave C2 P2-1: the Android app in a window made shorter at the same width (split screen, freeform) believes its bridge both ways", async () => {
  const p = await page({ foot: [1], native: "android" });
  const [cmp] = p.feet;
  // The composer keeps the focus while the window is made shorter (844 to 420) at the same width: the height at rest
  // stays the taller one.
  p.focus(p.field());
  p.frame();
  p.win.innerHeight = 420;
  p.win.layoutH = 420;
  p.vv.height = 420;
  p.resize();
  p.frame();
  for (const a of cmp.anims) a.playState = "finished";
  const n = cmp.anims.length;
  await sleep(60);
  // The keys over the shorter web view: 300px of it covered, the bridge believed though the window is short of 844.
  p.inset(300, { duration: 220 });
  assert.equal(p.prop("--app-h"), "120px", "what the keys leave of the shorter window");
  assert.equal(p.prop("--kb"), "300px", "the foot lifted onto the keys");
  assert.ok(p.kb());
  assert.equal(cmp.anims.length, n + 1, "the composer slid");
  assert.equal(cmp.anims.at(-1).opts.duration, 220);
  cmp.anims.at(-1).playState = "finished";
  await sleep(60);
  // Back: the keys go; the shorter window is the height at rest now, so nothing holds the keys' heights on.
  p.inset(0, { duration: 200 });
  assert.equal(p.prop("--app-h"), "", "whole at once");
  assert.equal(p.prop("--kb"), "");
  assert.ok(!p.kb(), "data-u-kb off with the field still focused");
  assert.equal(cmp.anims.length, n + 2, "slid down");
  assert.equal(cmp.anims.at(-1).opts.duration, 200);
  cmp.anims.at(-1).playState = "finished";
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "", "a later measure brings nothing back");
  assert.ok(!p.kb());
  // The keys again: measured against the shorter window as before.
  await sleep(60);
  p.inset(300, { duration: 220 });
  assert.equal(p.prop("--app-h"), "120px");
  assert.equal(p.prop("--kb"), "300px");
});

test("Wave C2: Android 8-10's app (adjustResize): the window ends at the keys, the bridge says 0, nothing lifted twice", async () => {
  const p = await page({ native: "android" });
  p.focus(p.field());
  p.win.innerHeight = 508;
  p.win.layoutH = 508;
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--kb"), "0px");
  p.win.innerHeight = 844;
  p.win.layoutH = undefined;
  p.vv.height = 844;
  p.resize();
  p.frame();
  assert.ok(!p.kb());
  assert.equal(p.prop("--app-h"), "");
});

test("a thread read to its end stays at its end and slides up with the composer; one scrolled back is left where it is", async () => {
  for (const [from, to] of [
    [2000 - 694, 2000 - 358],
    [200, 200],
  ]) {
    const p = await page({ foot: [1] });
    // The transcript's height follows the shell's: 150px of header and composer around it.
    const msgs = msgsEl(from, () => (parseFloat(p.prop("--app-h")) || 844) - 150);
    p.doc.msgs = msgs;
    p.focus(p.field());
    p.vv.height = 508;
    p.resize();
    p.frame();
    assert.equal(msgs.clientHeight, 358);
    assert.equal(msgs.scrollTop, to, from === 200 ? "scrolled back: left there" : "still at its end");
    if (from === 200) assert.equal(msgs.anims.length, 0, "scrolled back: no slide");
    else {
      assert.equal(msgs.anims.length, 1, "the transcript slides");
      assert.deepEqual(msgs.anims[0].frames[0], p.feet[0].anims[0].frames[0], "by the composer's own distance, with it");
      assert.equal(msgs.anims[0].opts.duration, 250);
    }
  }
});

test("Android: the transcript shrunk by the window before it is measured is still kept at its end", async () => {
  const p = await page();
  // Chrome (resizes-content) shrinks the layout, and the transcript with it, before any resize is handled here.
  const msgs = msgsEl(2000 - 694, () => p.win.innerHeight - 150);
  p.doc.msgs = msgs;
  p.focus(p.field());
  p.frame();
  p.win.innerHeight = 508;
  p.vv.height = 508;
  assert.equal(msgs.scrollHeight - msgs.scrollTop - msgs.clientHeight, 336, "336px from its end as it is measured");
  p.resize();
  p.frame();
  assert.ok(p.kb());
  assert.equal(msgs.scrollTop, 2000 - 358, "at its end");
});

test("iOS home-screen app (A.1): the window as short as the visual viewport, the layout viewport whole", async () => {
  const p = await page();
  p.focus(p.field());
  p.win.innerHeight = 508;
  p.win.layoutH = 844;
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--kb"), "336px");
});

test("the native iOS app with a pan reported: stale under DocumentScrollLock, the shell held at the top over the keys", async () => {
  // The native app holds its document at its top (MainViewController `DocumentScrollLock`): a pan WebKit still reports
  // is stale. Followed, it drew the whole app that far down, the composer under the keys (waves/active #30300 §1.2).
  for (const nativeKb of [336, 55]) {
    const p = await page({ native: true });
    p.focus(p.field());
    p.inset(nativeKb);
    p.frame();
    for (const offsetTop of [120, 200, 336]) {
      p.vv.height = 844 - nativeKb;
      p.vv.offsetTop = offsetTop;
      p.resize();
      p.frame();
      const at = `${nativeKb}px keys, offsetTop ${offsetTop}`;
      assert.equal(p.prop("--app-h"), `${844 - nativeKb}px`, at);
      assert.equal(p.prop("--vv-top"), "", `${at}: never pushed down`);
      assert.equal(p.prop("--kb"), `${nativeKb}px`, `${at}: the keys' top from the bridge alone`);
      assert.equal(p.kb(), nativeKb > 80, `${at}: data-u-kb`);
      assert.equal(p.root.hasAttribute("data-u-kb-bar"), nativeKb <= 80, `${at}: data-u-kb-bar`);
    }
  }
});

test("#30300: the native iPad's Shortcuts Bar (55px, a keyboard's case with something to paste) lifts the composer; the dock stays", async () => {
  const p = await page({ native: true, innerHeight: 1194, innerWidth: 834 });
  p.focus(p.field());
  p.frame();
  p.inset(55, { duration: 0 });
  assert.equal(p.prop("--app-h"), "1139px", "the shell is what the bar leaves");
  assert.equal(p.prop("--kb"), "55px", "what stands at the foot is lifted by it");
  assert.equal(p.prop("--vv-top"), "");
  assert.ok(p.root.hasAttribute("data-u-kb-bar"), "data-u-kb-bar");
  assert.ok(!p.kb(), "no data-u-kb: a bar is not the keyboard");
  assert.equal(p.root.dataset.uKbBar, "native", "the native app's bar (the phone's dock steps aside for this one alone)");
  // Measured again (a resize, a settle check): nothing rewritten.
  const w = p.root.writes;
  p.resize();
  p.frame();
  assert.equal(p.root.writes, w, "no redundant writes");
  // The bar grows to the full keyboard (a tap on the keyboard's own key): the keyboard now, the bar off.
  p.inset(336, { duration: 250 });
  assert.equal(p.prop("--app-h"), "858px");
  assert.ok(p.kb() && !p.root.hasAttribute("data-u-kb-bar"), "data-u-kb, no bar");
  p.inset(55, { duration: 250 });
  assert.ok(!p.kb() && p.root.hasAttribute("data-u-kb-bar"), "back to the bar");
  // The bar gone: everything taken off.
  p.inset(0, { duration: 0 });
  p.frame();
  for (const n of ["--app-h", "--kb", "--vv-top"]) assert.equal(p.prop(n), "", `${n} taken off`);
  assert.ok(!p.kb() && !p.root.hasAttribute("data-u-kb-bar"), "both attributes off");
});

test("#30300: iPadOS Safari and the home-screen app: the Shortcuts Bar's 55px short of the layout viewport is a bar", async () => {
  const p = await page({ innerHeight: 1194, innerWidth: 834 });
  p.focus(p.field());
  p.vv.height = 1139;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "1139px");
  assert.equal(p.prop("--kb"), "55px");
  assert.equal(p.prop("--vv-top"), "");
  assert.ok(p.root.hasAttribute("data-u-kb-bar") && !p.kb(), "a bar, not the keyboard");
  // Under ACCESSORY_MIN_PX (a hairline of rounding): nothing.
  p.vv.height = 1194 - 20;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "");
  assert.ok(!p.root.hasAttribute("data-u-kb-bar"));
  assert.equal(p.mod.ACCESSORY_MIN_PX, 24);
  // Back, then the field let go with the viewport whole: off at once.
  p.vv.height = 1139;
  p.resize();
  p.frame();
  assert.ok(p.root.hasAttribute("data-u-kb-bar"));
  p.blur();
  p.vv.height = 1194;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "");
  assert.ok(!p.root.hasAttribute("data-u-kb-bar"), "off once the viewport is whole");
  // Let go with the bar still reported (iOS saying nothing): off once stale, as the keyboard's heights are.
  p.focus(p.field());
  p.vv.height = 1139;
  p.resize();
  p.frame();
  p.blur();
  // The frame a page draws right after the let-go: the hold's 350ms run from it.
  p.frame();
  await sleep(450);
  p.frame();
  assert.equal(p.prop("--app-h"), "", "taken off once stale");
  assert.ok(!p.root.hasAttribute("data-u-kb-bar"));
});

test("#30300: the web's pan is clamped: the shell's foot never goes past the layout viewport's", async () => {
  const p = await page({ innerHeight: 1194, innerWidth: 834 });
  p.focus(p.field());
  for (const [height, offsetTop, top, kb] of [
    // A stale pan with the Shortcuts Bar: at most what the bar leaves room for.
    [1139, 120, "55px", "0px"],
    [1139, 30, "30px", "25px"],
    // The keyboard up and a pan larger than the room under it.
    [858, 500, "336px", "0px"],
    [858, 200, "200px", "136px"],
  ]) {
    p.vv.height = height;
    p.vv.offsetTop = offsetTop;
    p.resize();
    p.frame();
    const at = `${height}px seen, offsetTop ${offsetTop}`;
    assert.equal(p.prop("--vv-top"), top, at);
    assert.equal(p.prop("--kb"), kb, at);
    assert.ok(parseFloat(p.prop("--vv-top")) + parseFloat(p.prop("--app-h")) <= 1194, `${at}: top + appH within the layout viewport`);
  }
});

test("#30300: the native keyboard said a tick before the focus lands on the field (a contenteditable): applied and held", async () => {
  const p = await page({ native: true, innerHeight: 1194, innerWidth: 834 });
  // UIKit says the bar is up; WebKit has not handed the focus to the editor yet.
  p.inset(55, { duration: 0 });
  assert.equal(p.prop("--app-h"), "1139px", "applied at once, not dropped for want of a field");
  assert.ok(p.root.hasAttribute("data-u-kb-bar"));
  p.resize();
  p.frame();
  await sleep(450);
  p.frame();
  assert.equal(p.prop("--app-h"), "1139px", "held (no field was let go): not taken off as stale");
  p.focus({ isContentEditable: true, matches: () => false, closest: () => null, parentElement: null });
  p.frame();
  await sleep(600);
  p.frame();
  assert.equal(p.prop("--app-h"), "1139px", "the field has it now");
  assert.equal(p.prop("--kb"), "55px");
  // The same for the full keyboard.
  const q = await page({ native: true });
  q.inset(336, { duration: 250 });
  assert.equal(q.prop("--app-h"), "508px");
  assert.ok(q.kb());
  // A field let go and the keys still said to be up: the stale rule still takes them off.
  q.focus(q.field());
  q.frame();
  q.blur();
  q.resize();
  q.frame();
  await sleep(450);
  q.frame();
  assert.equal(q.prop("--app-h"), "", "a field let go: off once stale");
});

test("#30300: a phone's 44px toolbar keeps the dock (no data-u-kb); a desktop's focus writes nothing", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 800;
  p.resize();
  p.frame();
  assert.ok(!p.kb(), "44px short of the window is no keyboard: the dock stays");
  assert.equal(p.prop("--app-h"), "800px", "the shell is what can be seen");
  const d = await page({ innerHeight: 900, innerWidth: 1440, touch: false });
  const w = d.root.writes;
  const l = d.root.layoutReads;
  d.focus(d.field());
  d.frame();
  d.blur();
  await sleep(470);
  d.frame();
  assert.equal(d.root.writes - w, 0, "nothing written");
  assert.equal(d.root.layoutReads - l, 0, "no layout read");
  // A desktop window 55px short of its layout (a browser's own bar, no touch screen) is no Shortcuts Bar.
  d.focus(d.field());
  d.vv.height = 845;
  d.resize();
  d.frame();
  assert.equal(d.prop("--app-h"), "");
  assert.ok(!d.root.hasAttribute("data-u-kb-bar"));
});

test("the focus handed to a button (a sheet closing) keeps the heights until the keys are gone or stale", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 508;
  p.resize();
  p.frame();
  p.blur();
  p.focus({ matches: () => false, closest: () => null, tagName: "BUTTON" });
  p.frame();
  assert.equal(p.prop("--app-h"), "508px", "not dropped at once while the keys may still be going");
  await sleep(500);
  p.frame();
  assert.equal(p.prop("--app-h"), "", "taken off once stale");
});

test("a frame's field (an iframe) with the keys up on Android never re-bases the height at rest", async () => {
  const p = await page();
  p.focus({ matches: () => false, closest: () => null, tagName: "IFRAME" });
  p.win.innerHeight = 508;
  p.vv.height = 508;
  p.resize();
  p.frame();
  // The focus moves on to a field of the app's with the keys still up: they are seen.
  p.focus(p.field());
  p.frame();
  assert.ok(p.kb(), "the keyboard is up");
  assert.equal(p.prop("--app-h"), "508px");
});

test("ensureFieldVisible: above the keyboard and a pinned foot, 16px clear; a field in sight is left; a tall one by its top", async () => {
  const { ensureFieldVisible } = await load("shell/scrollWithin");
  const rect = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 390, width: 390 });
  const pane = { scrollTop: 0, scrollHeight: 2000, clientHeight: 700, clientTop: 0, matches: () => false, parentElement: null };
  pane.getBoundingClientRect = () => rect(50, 700);
  pane.scrollTo = ({ top }) => (pane.scrollTop = top);
  let feet = [];
  globalThis.getComputedStyle = (el) => ({ overflowY: el === pane ? "auto" : "visible" });
  globalThis.document = { querySelectorAll: () => feet };
  const field = (top, height = 40) => ({ parentElement: pane, getBoundingClientRect: () => rect(top - pane.scrollTop, height) });

  // Under the keyboard (what can be seen ends at 508): scrolled up until its foot is 16px above it.
  assert.equal(ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508 }), true);
  assert.equal(pane.scrollTop, 600 + 40 - (508 - 16));
  // In sight: left where it is.
  const at = pane.scrollTop;
  assert.equal(ensureFieldVisible(field(300 + at), { viewTop: 0, viewBottom: 508 }), false);
  assert.equal(pane.scrollTop, at);
  // A pinned foot (the answer bar) standing at 420: the field lands 16px above it.
  pane.scrollTop = 0;
  feet = [{ contains: () => false, getBoundingClientRect: () => rect(420, 88) }];
  ensureFieldVisible(field(450), { viewTop: 0, viewBottom: 508 });
  assert.equal(pane.scrollTop, 450 + 40 - (420 - 16));
  // A field inside the foot is not hidden by it.
  pane.scrollTop = 0;
  feet = [{ contains: () => true, getBoundingClientRect: () => rect(420, 88) }];
  assert.equal(ensureFieldVisible(field(430), { viewTop: 0, viewBottom: 508 }), false);
  // A field taller than what can be seen: its top in view.
  pane.scrollTop = 0;
  feet = [];
  ensureFieldVisible(field(900, 800), { viewTop: 0, viewBottom: 508 });
  assert.equal(pane.scrollTop, 900 - (50 + 16));
  // In no pane: nothing moves.
  assert.equal(ensureFieldVisible({ parentElement: null, getBoundingClientRect: () => rect(900, 40) }), false);

  // A tall draft already showing (its caret in sight): left where it is, never top-aligned away from the caret.
  pane.scrollHeight = 4000;
  pane.scrollTop = 1456;
  assert.equal(ensureFieldVisible(field(1456 + 50 - 1200, 1600), { viewTop: 0, viewBottom: 400 }), false);
  assert.equal(pane.scrollTop, 1456, "a tall textarea that shows is left alone");
  // A tall editor whose caret has gone under the keys: the caret brought into sight, nothing more.
  let caret = rect(450, 20);
  const editor = { ...field(1456 + 50 - 1200, 1600), isContentEditable: true, contains: () => true };
  globalThis.document = {
    querySelectorAll: () => [],
    getSelection: () => ({ rangeCount: 1, getRangeAt: () => ({ endContainer: {}, getBoundingClientRect: () => caret }) }),
  };
  assert.equal(ensureFieldVisible(editor, { viewTop: 0, viewBottom: 400 }), true);
  assert.equal(pane.scrollTop, 1456 + 470 - (400 - 16), "the caret's foot 16px above what can be seen");
  // Its caret in sight: nothing moves.
  caret = rect(200, 20);
  const at2 = pane.scrollTop;
  assert.equal(ensureFieldVisible(editor, { viewTop: 0, viewBottom: 400 }), false);
  assert.equal(pane.scrollTop, at2);

  // A field in an ask's answer bar: the whole bar (its Send under the field) brought above the keys, not the field alone.
  pane.scrollTop = 0;
  globalThis.document = { querySelectorAll: () => [] };
  const answerBar = { getBoundingClientRect: () => rect(398 - pane.scrollTop, 122) };
  const inBar = { ...field(410, 46), closest: (sel) => (sel === ".akb" ? answerBar : null) };
  assert.equal(ensureFieldVisible(inBar, { viewTop: 0, viewBottom: 508 }), true);
  assert.equal(pane.scrollTop, 520 - (508 - 16), "the bar's foot 16px above the keys");
});

test("ensureFieldVisible: a foot pinned beside the pane, not over it, takes nothing off what can be seen", async () => {
  const { ensureFieldVisible } = await load("shell/scrollWithin");
  const rect = (left, right, top, height) => ({ top, bottom: top + height, height, left, right, width: right - left });
  // The sidebar's column, 280px wide, the main pane to its right (or, right to left, to its left).
  for (const [side, col, main] of [["right", [0, 280], [280, 1280]], ["left", [1000, 1280], [0, 1000]]]) {
    const pane = { scrollTop: 0, scrollHeight: 2000, clientHeight: 480, clientTop: 0, matches: () => false, parentElement: null };
    pane.getBoundingClientRect = () => rect(...col, 0, 480);
    pane.scrollTo = ({ top }) => (pane.scrollTop = top);
    globalThis.getComputedStyle = (el) => ({ overflowY: el === pane ? "auto" : "visible" });
    let foot = main;
    globalThis.document = { querySelectorAll: () => [{ contains: () => false, getBoundingClientRect: () => rect(...foot, 320, 160) }] };
    const row = (top) => ({ parentElement: pane, getBoundingClientRect: () => rect(...col, top - pane.scrollTop, 32) });
    // In sight, level with the main pane's answer bar: nothing moves.
    assert.equal(ensureFieldVisible(row(440), { margin: 0 }), false, `the main pane on the ${side}`);
    assert.equal(pane.scrollTop, 0);
    // Past the column's own foot: as far as that foot, never the bar's top.
    assert.equal(ensureFieldVisible(row(470), { margin: 0 }), true);
    assert.equal(pane.scrollTop, 470 + 32 - 480);
    // One over any of the pane still counts.
    pane.scrollTop = 0;
    foot = [140, 1140];
    assert.equal(ensureFieldVisible(row(440), { margin: 0 }), true);
    assert.equal(pane.scrollTop, 440 + 32 - 320);
  }
});

test("ensureFieldVisible: a field at fault shows with its sentence, clear of the pinned foot; on its side, the field alone", async () => {
  const { ensureFieldVisible } = await load("shell/scrollWithin");
  const rect = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 390, width: 390 });
  /** A pane `height` tall with the wizard's 65px foot pinned at its end; its field (26px label, 44px input, `said` px of sentence) `top` down. */
  const wizard = (height, top, said, fault = true) => {
    const pane = { scrollTop: 0, scrollHeight: 2000, clientHeight: height, clientTop: 0, matches: () => false, parentElement: null };
    pane.getBoundingClientRect = () => rect(0, height);
    pane.scrollTo = ({ top }) => (pane.scrollTop = top);
    globalThis.getComputedStyle = (el) => ({ overflowY: el === pane ? "auto" : "visible" });
    globalThis.document = { querySelectorAll: () => [{ contains: () => false, getBoundingClientRect: () => rect(height - 65, 65) }] };
    const whole = { getBoundingClientRect: () => rect(top - pane.scrollTop, 26 + 44 + said) };
    const input = { parentElement: pane, getBoundingClientRect: () => rect(top + 26 - pane.scrollTop, 44), closest: (sel) => (fault && sel === ".u-field[data-state='error']" ? whole : null) };
    return { pane, input, whole, foot: height - 65, moved: ensureFieldVisible(input, { viewTop: 0, viewBottom: height }) };
  };

  // Upright, the keys up: the input already shows, its sentence is under the foot. The whole field is brought clear.
  let w = wizard(508, 350, 40);
  assert.equal(w.moved, true);
  assert.equal(w.whole.getBoundingClientRect().bottom, w.foot - 16, "the sentence's foot 16px above the pinned foot");
  assert.ok(w.whole.getBoundingClientRect().top >= 16, "its label in sight too");
  // Not at fault: the field alone, as ever.
  w = wizard(508, 350, 40, false);
  assert.equal(w.moved, false, "it was clear already");

  // On its side the whole does not fit over the foot, and some of it shows while the input is under the foot: the input
  // is still brought clear, never left there as a tall draft that shows is.
  for (const height of [190, 210]) {
    w = wizard(height, height - 65 - 35, 60);
    assert.ok(130 + 32 > w.foot, "the whole does not fit");
    assert.equal(w.moved, true, `${height}px: scrolled`);
    const at = w.input.getBoundingClientRect();
    assert.ok(at.top >= 16 && at.bottom <= w.foot - 16, `${height}px: the input is clear (${at.top} to ${at.bottom}, the foot at ${w.foot})`);
  }
});

test("#22178 addendum 2: a field brought above the keys glides there with them: the slide's length, at once when nothing slides", async () => {
  const inPane = (p) => p.field({ closest: () => null });
  // The web's keys: the slide's 250ms.
  const w = await page({ foot: [1], countSeen: true });
  w.focus(inPane(w));
  w.vv.height = 508;
  w.resize();
  w.frame();
  assert.equal(globalThis.__seenOpts?.duration, 250, "eased with the keys' slide");
  // The focus moving on to the next field with the keys already up: a short glide.
  globalThis.__seenOpts = undefined;
  w.focus(inPane(w));
  w.frame();
  assert.equal(globalThis.__seenOpts?.duration, 180, "the next field: 180ms");
  // The native keys' own length; 0ms: at once.
  for (const [meta, ms] of [
    [{ duration: 400 }, 400],
    [{ duration: 0 }, 0],
  ]) {
    const n = await page({ foot: [1], native: true, countSeen: true });
    n.focus(inPane(n));
    n.frame();
    n.inset(336, meta);
    assert.equal(globalThis.__seenOpts?.duration, ms, `native ${J(meta)}`);
  }
  // Less motion asked for: at once.
  const r = await page({ foot: [1], reduce: true, countSeen: true });
  r.focus(inPane(r));
  r.vv.height = 508;
  r.resize();
  r.frame();
  assert.equal(globalThis.__seenOpts?.duration, 0, "reduced motion: at once");
});

test("#22178 addendum 2: a field's pane eases to it with the keys (their curve, their length), a finger taking it over at once", async () => {
  const { ensureFieldVisible, cancelFieldScroll, bezier } = await load("shell/scrollWithin");
  // The keyboard's curve: 0 and 1 at its ends, rising, most of the way early (iOS's spring: over 80% by 100ms, about
  // 95% by 167ms of 250).
  assert.equal(bezier(0), 0);
  assert.equal(bezier(1), 1);
  assert.ok(bezier(100 / 250) > 0.8 && bezier(100 / 250) < 0.9 && bezier(167 / 250) > 0.93, `${bezier(0.4)} ${bezier(0.668)}`);
  for (let x = 0.05; x < 1; x += 0.05) assert.ok(bezier(x) >= bezier(x - 0.05), `rising at ${x}`);

  const rect = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 390, width: 390 });
  const listeners = new Map();
  const pane = {
    scrollTop: 0,
    scrollHeight: 2000,
    clientHeight: 700,
    clientTop: 0,
    matches: () => false,
    parentElement: null,
    scrolled: 0,
    addEventListener: (type, fn, opts) => {
      listeners.set(type, fn);
      opts?.signal?.addEventListener("abort", () => listeners.get(type) === fn && listeners.delete(type));
    },
  };
  pane.getBoundingClientRect = () => rect(50, 700);
  pane.scrollTo = ({ top }) => ((pane.scrolled++, (pane.scrollTop = top)));
  globalThis.getComputedStyle = (el) => ({ overflowY: el === pane ? "auto" : "visible" });
  globalThis.document = { querySelectorAll: () => [] };
  let frames = [];
  globalThis.requestAnimationFrame = (f) => (frames.push(f), frames.length);
  globalThis.cancelAnimationFrame = (id) => (frames[id - 1] = null);
  const run = (now) => {
    const now_ = frames;
    frames = [];
    for (const f of now_) f?.(now);
  };
  const field = (top, height = 40) => ({ parentElement: pane, getBoundingClientRect: () => rect(top - pane.scrollTop, height) });
  const to = 600 + 40 - (508 - 16);

  // Eased over 250ms: nothing at once, partway at 100ms (the curve's 83%), there at the end, and no jump on the way.
  assert.equal(ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508, duration: 250 }), true);
  assert.equal(pane.scrollTop, 0, "not at once");
  assert.equal(pane.scrolled, 0, "no instant scrollTo");
  run(1000);
  assert.equal(pane.scrollTop, 0, "starts where it was");
  run(1100);
  assert.equal(pane.scrollTop, Math.round(to * bezier(100 / 250)), "partway, on the keyboard's curve");
  run(1250);
  assert.equal(pane.scrollTop, to, "there once the keys are");
  assert.equal(frames.length, 0, "and done");
  assert.equal(listeners.size, 0, "its finger watch taken off");

  // A finger on the pane mid-way takes it over: the scroll stops where it is.
  pane.scrollTop = 0;
  ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508, duration: 250 });
  run(2000);
  run(2050);
  const held = pane.scrollTop;
  assert.ok(held > 0 && held < to, `partway: ${held}`);
  listeners.get("pointerdown")();
  run(2100);
  run(2300);
  assert.equal(pane.scrollTop, held, "a finger stops it where it is");

  // A newer one replaces the one under way; cancelFieldScroll stops any.
  pane.scrollTop = 0;
  ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508, duration: 250 });
  run(3000);
  ensureFieldVisible(field(700), { viewTop: 0, viewBottom: 508, duration: 250 });
  run(3010);
  run(3300);
  assert.equal(pane.scrollTop, 700 + 40 - (508 - 16), "the newer target, not the old");
  pane.scrollTop = 0;
  ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508, duration: 250 });
  cancelFieldScroll();
  run(4000);
  run(4300);
  assert.equal(pane.scrollTop, 0, "cancelled: nothing moves");

  // No duration (every other caller): at once, as before.
  ensureFieldVisible(field(600), { viewTop: 0, viewBottom: 508 });
  assert.equal(pane.scrollTop, to);
  assert.equal(frames.length, 0);

  // The pinned feet that now count: Places' drawer's actions, a deliverable's foot and pages, Review's foot.
  for (const sel of [".pdr > .pdf", ".dlv-foot", ".dlv-bottom", ".rvft"]) {
    pane.scrollTop = 0;
    let asked = "";
    globalThis.document = { querySelectorAll: (q) => ((asked = q), [{ contains: () => false, getBoundingClientRect: () => rect(420, 88) }]) };
    ensureFieldVisible(field(450), { viewTop: 0, viewBottom: 508 });
    assert.ok(asked.split(", ").includes(sel), `${sel} is a pinned foot: ${asked}`);
    assert.equal(pane.scrollTop, 450 + 40 - (420 - 16), `${sel}: the field lands 16px above it`);
  }
});

test("the model picker's host: the library slides it where it sees the keys, the shell where it sees none (Safari going down, A.1 both ways)", async () => {
  // Safari: the library sees the keys come (its reading 336, `data-keyboard`) and slides the host itself, before the
  // shell's frame; the shell's `--kb` then holds it where it is.
  const p = await page();
  const { lib, host, sheet } = p.picker();
  p.focus(p.field());
  p.vv.height = 508;
  lib.inset = 336;
  p.resize();
  p.frame();
  assert.equal(p.prop("--kb"), "336px");
  assert.equal(sheet.getBoundingClientRect().bottom, 508, "on the keys");
  assert.equal(host.anims.length, 0, "the library's to slide: never a second slide");
  // Going down: the library sees the keys go first (its reading 0, no mark) while `data-u-kb` still holds the host at
  // `--kb`, so it sees no move and slides nothing (#18443 Review 2 P2-1). The shell's write drops the host: slid.
  await sleep(60);
  lib.inset = 0;
  p.blur();
  p.vv.height = 844;
  p.resize();
  p.frame();
  assert.ok(!p.kb());
  assert.equal(host.anims.length, 1, "the shell slides the host down");
  const [down] = host.anims;
  assert.equal(down.id, "pill-kb");
  assert.deepEqual(down.frames, [{ translate: "0 -336px" }, { translate: "0 0" }], "from where the sheet stood");
  assert.equal(down.opts.duration, 250);
  assert.equal(sheet.getBoundingClientRect().bottom, 508, "0px jump as the slide starts");
  assert.equal(sheet.anims.length, 0, "the host is slid, not the sheet inside it");

  // An iOS home-screen app (A.1): the window as short as the visual viewport, the library's reading 0 both ways, whether
  // it marks the host for the keys (ui-sdk from 0.1.0-beta.26, a field in it focused) or not.
  for (const marked of [false, true]) {
    const a = await page();
    const pk = a.picker();
    pk.lib.marked = marked;
    a.focus(a.field());
    a.win.innerHeight = 508;
    a.win.layoutH = 844;
    a.vv.height = 508;
    a.resize();
    a.frame();
    assert.equal(a.prop("--kb"), "336px");
    assert.equal(pk.host.anims.length, 1, "slid up by the shell");
    assert.deepEqual(pk.host.anims[0].frames[0], { translate: "0 336px" });
    pk.host.anims[0].playState = "finished";
    await sleep(60);
    pk.lib.marked = false;
    a.blur();
    a.win.innerHeight = 844;
    a.vv.height = 844;
    a.resize();
    a.frame();
    assert.equal(pk.host.anims.length, 2, "and down");
    assert.deepEqual(pk.host.anims[1].frames[0], { translate: "0 -336px" });
  }
});

test("a field brought into sight while a jump's slide still runs (a small step, a focus) reads the pinned bar where it comes to rest", async () => {
  const p = await page({ foot: [1] });
  const [bar] = p.feet;
  bar.contains = () => false;
  const rect = (top, height) => ({ top, bottom: top + height, height, left: 0, right: 390, width: 390 });
  // A pane a finger could take an eased scroll from (#22178 addendum 2: the next field glides into sight).
  const pane = { scrollTop: 0, scrollHeight: 2000, clientHeight: 700, clientTop: 0, matches: () => false, parentElement: null, addEventListener: () => undefined };
  pane.getBoundingClientRect = () => rect(50, 700);
  pane.scrollTo = ({ top }) => (pane.scrollTop = top);
  globalThis.getComputedStyle = (el) => ({ overflowY: el === pane ? "auto" : "visible" });
  const field = (top) => p.field({ parentElement: pane, getBoundingClientRect: () => rect(top - pane.scrollTop, 40) });

  // The keys come up with a field high in the pane: the bar slides up from under them.
  p.focus(field(100));
  p.vv.height = 508;
  p.resize();
  p.frame();
  const [slide] = bar.anims;
  assert.equal(slide.id, "pill-kb");
  // A third of the way: the bar still 224px below where it comes to rest (428), off what can be seen.
  slide.progress = 1 / 3;
  assert.equal(Math.round(bar.getBoundingClientRect().top), 428 + 224);

  // The focus moves to a field at 440 (its foot at 480): under where the bar will stand. Brought 16px above the bar
  // at rest, not left there because the bar on its way was still out of sight (#18443 Review 2 M3).
  p.focus(field(440));
  p.frame();
  assert.equal(pane.scrollTop, 480 - (428 - 16), "above the bar where it comes to rest");
  assert.equal(slide.playState, "running", "the slide goes on");
  assert.ok(Math.abs(slide.progress - 1 / 3) < 1e-9, "from where it was: nothing moved on screen");

  // A small step within the slide (8px: under a jump, so nothing is slid or stopped) brings the field into sight
  // against the bar's rest as well.
  pane.scrollTop = 0;
  await sleep(40);
  p.vv.height = 500;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "500px");
  assert.equal(bar.anims.length, 1, "no new slide for a small step");
  assert.equal(slide.playState, "running");
  assert.equal(pane.scrollTop, 480 - (420 - 16), "above the bar where it comes to rest (500 - 80)");
  assert.ok(Math.abs(slide.progress - 1 / 3) < 1e-9);
});

// itm_01MA75243CX1CJWZJY3KXN3AKV (#30300 Review 1 residuals M1-M5, N1).

test("#30300 M3: the native bar said as a bar stays one past 80px (a hovering Shortcuts Bar's gap counted); `native` marked", async () => {
  const p = await page({ native: true, innerHeight: 1194, innerWidth: 834 });
  p.focus(p.field());
  p.frame();
  // A 69pt bar held 20pt over the foot: 89pt said, over the keyboard's floor.
  p.inset(89, { duration: 0, bar: true });
  assert.equal(p.prop("--app-h"), "1105px", "the shell ends at the bar's top, the gap under it included");
  assert.equal(p.prop("--kb"), "89px");
  assert.ok(!p.kb(), "never the keyboard");
  assert.equal(p.root.dataset.uKbBar, "native", "the native app's bar");
  // The same height said without `bar` (no word from the bridge): the height alone decides, as before.
  p.inset(89, { duration: 0 });
  assert.ok(p.kb() && !p.root.hasAttribute("data-u-kb-bar"), "a keyboard-sized cover with no word is the keyboard");
  p.inset(89, { duration: 0, bar: true });
  assert.ok(!p.kb() && p.root.dataset.uKbBar === "native", "the word alone, the height unchanged, is heard");
  // The full keys, then back to the bar, then gone.
  p.inset(336, { duration: 250 });
  assert.ok(p.kb() && !p.root.hasAttribute("data-u-kb-bar"));
  p.inset(89, { duration: 250, bar: true });
  assert.ok(!p.kb() && p.root.dataset.uKbBar === "native");
  p.inset(0, { duration: 0 });
  p.frame();
  assert.ok(!p.kb() && !p.root.hasAttribute("data-u-kb-bar"), "both off");
  for (const n of ["--app-h", "--kb", "--vv-top"]) assert.equal(p.prop(n), "", `${n} taken off`);
});

test("#30300 M4: a bar read off the web's viewport is unmarked (the phone's dock stays); the native app's is `native`", async () => {
  const w = await page({ innerHeight: 1194, innerWidth: 834 });
  w.focus(w.field());
  w.vv.height = 1139;
  w.resize();
  w.frame();
  assert.equal(w.root.dataset.uKbBar, "", "iPadOS Safari's bar: data-u-kb-bar, no value");
  // A phone's 44px toolbar: a bar, unmarked: dock.css and unified.css hide nothing for it.
  const t = await page();
  t.focus(t.field());
  t.vv.height = 800;
  t.resize();
  t.frame();
  assert.equal(t.root.dataset.uKbBar, "");
  // A phone's hardware keyboard in the native app: its bar said by the bridge.
  const n = await page({ native: true });
  n.focus(n.field());
  n.frame();
  n.inset(55, { duration: 0, bar: true });
  assert.equal(n.root.dataset.uKbBar, "native");
  assert.ok(!n.kb());
  // Measured again: nothing rewritten.
  const writes = n.root.writes;
  n.resize();
  n.frame();
  assert.equal(n.root.writes, writes, "no redundant writes");
});

test("#30300 M1: the native iOS app never follows a pan, the bridge's keys said yet or not", async () => {
  const p = await page({ native: true, innerHeight: 1194, innerWidth: 834 });
  p.focus(p.field());
  // WebKit's viewport short by a bar and panned, the bridge silent (0): still held at the top.
  p.vv.height = 1139;
  p.vv.offsetTop = 40;
  p.resize();
  p.frame();
  assert.ok(p.root.hasAttribute("data-u-kb-bar"));
  assert.equal(p.prop("--vv-top"), "", "never pushed down");
  assert.equal(p.prop("--kb"), "55px", "what the viewport leaves under the shell");
  // The web's pan is followed (clamped) as before.
  const w = await page({ innerHeight: 1194, innerWidth: 834 });
  w.focus(w.field());
  w.vv.height = 1139;
  w.vv.offsetTop = 40;
  w.resize();
  w.frame();
  assert.equal(w.prop("--vv-top"), "40px");
});

test("#30300 N1: a visual viewport ending in .5 never lets the shell's foot a pixel past the layout viewport's", async () => {
  const p = await page();
  p.focus(p.field());
  p.vv.height = 507.5;
  p.vv.offsetTop = 400;
  p.resize();
  p.frame();
  assert.equal(p.prop("--app-h"), "508px");
  assert.equal(p.prop("--vv-top"), "336px", "the room the drawn shell leaves (844 - 508), not 337");
  assert.ok(parseFloat(p.prop("--vv-top")) + parseFloat(p.prop("--app-h")) <= 844);
  // The keys' share from the same whole pixels (844 - 336 - 508), never Math.round(0.5)'s stray pixel.
  assert.equal(p.prop("--kb"), "0px");
  assert.equal(parseFloat(p.prop("--vv-top")) + parseFloat(p.prop("--app-h")) + parseFloat(p.prop("--kb")), 844, "whole, adding up to the layout's");
});

test("#30300 M2: under the bar, the next field is eased into sight from where the shell is drawn (`--vv-top`)", async () => {
  const p = await page({ innerHeight: 1194, innerWidth: 834, countSeen: true });
  p.focus(p.field());
  // The bar up and a pan past the room it leaves: the shell drawn from 55px, not the 120px reported.
  p.vv.height = 1139;
  p.vv.offsetTop = 120;
  p.resize();
  p.frame();
  assert.equal(p.prop("--vv-top"), "55px");
  assert.ok(p.root.hasAttribute("data-u-kb-bar") && !p.kb());
  const seen = globalThis.__seen;
  // The focus moves on to the next field with the bar still up: eased to it, from the shell's own top.
  p.focus(p.field());
  p.frame();
  assert.ok(globalThis.__seen > seen, "the next field is brought into sight under the bar too");
  assert.equal(globalThis.__seenOpts.viewTop, 55, "from --vv-top, never the stale pan");
  assert.equal(globalThis.__seenOpts.viewBottom, 55 + 1139);
});

/**
 * `ResizeObserver` stood in while `fn` runs: each one made is kept (`ros`), with what it observes (`els`), whether it is
 * still connected (`live`) and its callback (`cb`), which the test calls as the browser would, after the library's own.
 */
async function withResizeObservers(fn) {
  const ros = [];
  const had = Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver");
  globalThis.ResizeObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.els = [];
      this.live = true;
      ros.push(this);
    }
    observe(el) {
      this.els.push(el);
    }
    disconnect() {
      this.live = false;
    }
  };
  try {
    await fn(ros);
  } finally {
    if (had) Object.defineProperty(globalThis, "ResizeObserver", had);
    else delete globalThis.ResizeObserver;
  }
}

/** The pointer driver's `content-resize` spring for a sheet's new size, as @ui-sdk/core sheet-pointer.js starts it. */
const spring = (sheet) => sheet.animate([{ translate: "0 -24px" }, { translate: "0 0" }], { duration: 400, fill: "backwards" });

test("pointer-sheet parity: the native app's keys are `data-u-kb=\"native\"` (as its bar is), the web's `\"\"`", async () => {
  const n = await page({ native: true });
  n.focus(n.field());
  n.inset(336, { duration: 250 });
  assert.equal(n.root.dataset.uKb, "native", "the bridge's keys");
  assert.equal(n.prop("--kb"), "336px");
  assert.equal(n.prop("--app-h"), "508px");
  const writes = n.root.writes;
  n.inset(336, { duration: 250 });
  assert.equal(n.root.writes, writes, "said again: nothing written");
  n.inset(0, { duration: 250 });
  assert.ok(!n.kb(), "gone with the bridge's word");

  const w = await page();
  w.focus(w.field());
  w.vv.height = 508;
  w.resize();
  w.frame();
  assert.equal(w.root.dataset.uKb, "", "the web's keys: unmarked");
  assert.equal(w.prop("--kb"), "336px");
});

test("pointer-sheet parity: a second jump on the web (a prediction bar, both ways) is the library's to slide, never the shell's", async () => {
  await withResizeObservers(async (ros) => {
    const p = await page();
    const { lib, host, sheet } = p.picker({ driver: "pointer" });
    p.focus(p.field());
    p.vv.height = 508;
    lib.inset = 336;
    p.resize();
    p.frame();
    assert.equal(p.root.dataset.uKb, "");
    assert.equal(sheet.getBoundingClientRect().bottom, 508, "on the keys");
    // The keys grow by a 44px prediction bar while `data-u-kb` is up: the library reads them at once on its host (its
    // own reading stands, not the shell's `--kb` from the frame before) and slides it.
    p.vv.height = 464;
    lib.inset = 380;
    assert.equal(getComputedStyle(host).getPropertyValue("--keyboard-inset"), "380px", "the library's own reading, before the shell's frame");
    assert.equal(sheet.getBoundingClientRect().bottom, 464, "at once: no teleport a frame later");
    p.resize();
    p.frame();
    assert.equal(p.prop("--kb"), "380px");
    assert.equal(sheet.getBoundingClientRect().bottom, 464);
    // ...and shrink back.
    p.vv.height = 508;
    lib.inset = 336;
    p.resize();
    p.frame();
    assert.equal(sheet.getBoundingClientRect().bottom, 508);
    assert.equal(host.anims.length, 0, "the shell never slides a host the library marks on the web");
    assert.equal(ros.length, 0, "nor holds the driver's springs there: the library lays it out at once (`relayout(true)`)");
  });
});

test("pointer-sheet parity: under the native iOS app's keys a host WebKit has the library mark (a stale pan) is still the shell's", async () => {
  await withResizeObservers(async (ros) => {
    const n = await page({ native: true });
    const { lib, host, sheet } = n.picker({ driver: "pointer" });
    n.focus(n.field());
    // WebKit's stale `offsetTop` under `DocumentScrollLock`: the library reads 40px of keys and marks its host.
    lib.inset = 40;
    assert.ok(host.hasAttribute("data-keyboard"));
    assert.equal(sheet.getBoundingClientRect().bottom, 804);
    n.inset(336, { duration: 250 });
    assert.equal(n.root.dataset.uKb, "native");
    assert.equal(getComputedStyle(host).getPropertyValue("--keyboard-inset"), "336px", "the bridge's keys, over the library's mark");
    assert.equal(host.anims.length, 1, "slid by the shell");
    assert.equal(host.anims[0].id, "pill-kb");
    assert.deepEqual(host.anims[0].frames[0], { translate: "0 296px" }, "from where the sheet stood (804)");
    assert.equal(sheet.getBoundingClientRect().bottom, 804, "no jump as the slide starts");
    assert.equal(ros.length, 1, "the driver's spring held for a host of the shell's");
    host.anims[0].finish();
    assert.equal(sheet.getBoundingClientRect().bottom, 508, "on the keys");
    // Going: still the shell's (the native keys were on the root as it wrote), slid back to the library's reading.
    n.inset(0, { duration: 250 });
    assert.ok(!n.kb());
    assert.equal(host.anims.length, 2, "slid down by the shell");
    assert.deepEqual(host.anims[1].frames[0], { translate: "0 -296px" });
  });
});

test("pointer-sheet parity: a host the shell slides holds the pointer driver's spring for it, once, never a later one", async () => {
  await withResizeObservers(async (ros) => {
    // An iOS home-screen app (A.1): the library reads 0 both ways; the shell moves the host.
    const a = await page();
    const { host, sheet } = a.picker({ driver: "pointer" });
    // A style's motion on the sheet (a transition of its own), not its driver's: never held.
    const own = Object.assign(sheet.animate([{ translate: "0 0px" }, { translate: "0 0" }], { duration: 400 }), { transitionProperty: "opacity" });
    a.focus(a.field());
    a.win.innerHeight = 508;
    a.win.layoutH = 844;
    a.vv.height = 508;
    a.resize();
    a.frame();
    assert.equal(a.prop("--kb"), "336px");
    assert.equal(host.anims.length, 1, "the shell slides the host");
    assert.equal(ros.length, 1, "one look for the driver's spring");
    assert.equal(ros[0].els.length, 1);
    assert.equal(ros[0].els[0], sheet, "on the sheet");
    // Two frames on (the frame's own rounds ran them) it is let go of: never called, it never finishes a later spring.
    assert.equal(ros[0].live, false, "let go of in two frames");
    // Its slide up played out: the sheet stands on the keys.
    host.anims[0].finish();
    assert.equal(sheet.getBoundingClientRect().bottom, 508);

    // The keys going down with a resize the library lays out after the shell's write, in the same frame: its spring
    // for the sheet's new size is finished as it starts, before it is painted; nothing else is.
    await sleep(60);
    a.blur();
    a.win.innerHeight = 844;
    a.vv.height = 844;
    a.resize();
    assert.ok(a.pending() > 0);
    // The shell's frame; then, as a browser calls observers after a frame's script and before its paint, the library's
    // (made first) starts its spring and ours is called after it.
    a.tick();
    assert.ok(!a.kb());
    assert.equal(host.anims.length, 2, "slid down by the shell");
    assert.equal(ros.length, 2);
    assert.equal(ros[1].live, true);
    const s = spring(sheet);
    ros[1].cb([]);
    assert.equal(s.playState, "finished", "the driver's spring finished at its end (its own onfinish settles it)");
    assert.equal(own.playState, "running", "a motion of the sheet's from before is left alone");
    assert.equal(host.anims[1].playState, "running", "the shell's slide goes on");
    assert.equal(ros[1].live, false, "it looks once");
    a.frame();
    // A later change of the sheet's own content still springs as it should.
    const later = spring(sheet);
    assert.ok(ros.every((r) => !r.live));
    assert.equal(later.playState, "running");
  });
});

test("pointer-sheet parity (Review 1 P2-1): keys moving while the driver still moves the sheet (its rise) leave its retarget running", async () => {
  await withResizeObservers(async (ros) => {
    const a = await page();
    const { host, sheet } = a.picker({ driver: "pointer" });
    // The driver's rise, still running as the keys come (an iOS home-screen app: the shell's to move).
    const rise = sheet.animate([{ translate: "0 0px" }, { translate: "0 0" }], { duration: 500, fill: "backwards" });
    a.focus(a.field());
    a.win.innerHeight = 508;
    a.win.layoutH = 844;
    a.vv.height = 508;
    a.resize();
    a.tick();
    assert.equal(host.anims.length, 1, "the shell slides the host");
    assert.equal(ros.length, 0, "no look for a spring: the driver's own motion is under way");
    // The library retargets its rise for the new size (cancels it, starts another from where it is): left running.
    rise.cancel();
    const retarget = spring(sheet);
    a.frame();
    assert.equal(retarget.playState, "running", "the rise goes on to its new rest, never popped there in a frame");
  });
});

test("pointer-sheet parity (Review 1 P2-2): a pointer-driver sheet the keys also resize is slid from where its top stood", async () => {
  // A sheet taller than the keys leave: 726px at most (86dvh), else what is left under a 56px gap.
  const clamped = (foot) => Math.min(726, foot - 56);
  const a = await page();
  const { host, sheet } = a.picker({ driver: "pointer", height: clamped });
  assert.deepEqual([sheet.getBoundingClientRect().top, sheet.getBoundingClientRect().bottom], [118, 844]);
  a.focus(a.field());
  a.win.innerHeight = 508;
  a.win.layoutH = 844;
  a.vv.height = 508;
  a.resize();
  a.frame();
  assert.equal(host.anims.length, 1);
  assert.deepEqual(host.anims[0].frames[0], { translate: "0 62px" }, "by its top's move (118 to 56), not its foot's (336)");
  const start = sheet.getBoundingClientRect();
  assert.equal(start.top, 118, "no jump of its top as the slide starts");
  assert.ok(start.bottom >= 508 && start.bottom <= 844, `its foot between where it stood and where it comes to rest: ${start.bottom}`);
  host.anims[0].progress = 0.5;
  const mid = sheet.getBoundingClientRect();
  assert.ok(mid.top > 56 && mid.top < 118 && mid.bottom > 508 && mid.bottom < 844, "on its way, both edges");
  host.anims[0].finish();
  assert.deepEqual([sheet.getBoundingClientRect().top, sheet.getBoundingClientRect().bottom], [56, 508]);
  // And down: from 56 back to 118.
  await sleep(60);
  a.blur();
  a.win.innerHeight = 844;
  a.vv.height = 844;
  a.resize();
  a.frame();
  assert.equal(host.anims.length, 2);
  assert.deepEqual(host.anims[1].frames[0], { translate: "0 -62px" });
  assert.equal(sheet.getBoundingClientRect().top, 56, "no jump of its top going down either");

  // The scroll-snap driver's host still moves by its inset (it places its sheet a frame later).
  const b = await page();
  const pk = b.picker({ height: clamped });
  b.focus(b.field());
  b.win.innerHeight = 508;
  b.win.layoutH = 844;
  b.vv.height = 508;
  b.resize();
  b.frame();
  assert.deepEqual(pk.host.anims[0].frames[0], { translate: "0 336px" });
});

test("pointer-sheet parity (Review 2 residual P2): a clamped pointer sheet its driver still raises is slid by its host's inset, its retarget left running", async () => {
  await withResizeObservers(async (ros) => {
    const clamped = (foot) => Math.min(726, foot - 56);
    const a = await page();
    const { host, sheet } = a.picker({ driver: "pointer", height: clamped });
    // Its rise still running as the keys come (an iOS home-screen app: the shell's to move).
    const rise = sheet.animate([{ translate: "0 0px" }, { translate: "0 0" }], { duration: 500, fill: "backwards" });
    a.focus(a.field());
    a.win.innerHeight = 508;
    a.win.layoutH = 844;
    a.vv.height = 508;
    a.resize();
    a.tick();
    assert.equal(ros.length, 0, "its spring not held: the driver's own motion is under way");
    assert.equal(host.anims.length, 1, "the shell slides the host");
    // The driver's retarget keeps the sheet's extent from the host's foot: the host's move is its inset's (336), never
    // its top's (62), which would add the change of height (274) to where the retarget draws it as the slide starts.
    assert.deepEqual(host.anims[0].frames[0], { translate: "0 336px" });
    rise.cancel();
    const retarget = spring(sheet);
    a.frame();
    assert.equal(retarget.playState, "running", "the retarget goes on to its new rest");
  });
});

/** An iPad on its side, 1376x1032, its page `page` px tall (the layout viewport, and what is fixed in it). */
async function ipad({ page: tall = 1032, innerWidth = 1376, innerHeight = 1032, ...more } = {}) {
  const p = await page({ innerWidth, innerHeight, screen: [1032, 1376], ...more });
  p.pageH = (h) => void (p.win.layoutH = h);
  p.pageH(tall);
  return p;
}
const NONE = { "--app-h": "", "--kb": "", "--vv-top": "" };
const heightsOf = (p) => ({ "--app-h": p.prop("--app-h"), "--kb": p.prop("--kb"), "--vv-top": p.prop("--vv-top") });
/** Nothing of the keyboard's on the root: no mark, no `--kb`, no `--vv-top`; `--app-h` is `appH`. */
function clampedTo(p, appH, what) {
  assert.deepEqual(heightsOf(p), { ...NONE, "--app-h": appH }, what);
  assert.ok(!p.kb() && !p.root.hasAttribute("data-u-kb-bar"), `${what}: no keyboard's mark`);
}

test("#59804: a page left taller than its window (1376 > 1032, no field): clamped by --app-h alone, taken off once it catches up", async () => {
  for (const said of ["resize", "orientationchange", "pageshow", "visibilitychange", "focus"]) {
    const p = await ipad({ foot: [1] });
    clampedTo(p, "", `${said}: a whole page`);
    p.pageH(1376);
    p.fire(said);
    p.frame();
    clampedTo(p, "1032px", `${said}: clamped`);
    assert.equal(p.feet[0].anims.length, 0, `${said}: nothing slid`);
    // Measured again and again: neither taken off nor written again (body is not sized by --app-h).
    const w = p.root.writes;
    for (let i = 0; i < 5; i++) {
      p.resize();
      p.fire("resize");
      p.frame();
    }
    assert.equal(p.root.writes - w, 0, `${said}: no oscillation`);
    p.pageH(1032);
    p.resize();
    p.frame();
    clampedTo(p, "", `${said}: the page caught up`);
  }
});

test("#59804: what is fixed alone left too tall, and a page too tall as the app starts, are clamped too; 1px of rounding is not", async () => {
  const p = await ipad();
  p.win.fixedH = 1376;
  p.fire("resize");
  p.frame();
  clampedTo(p, "1032px", "what is fixed alone");
  p.win.fixedH = 1033;
  p.fire("resize");
  p.frame();
  clampedTo(p, "", "1px");
  p.win.fixedH = undefined;
  // The app started in it: the engine started again over the same page.
  p.pageH(1376);
  p.mod.startViewport()();
  clampedTo(p, "1032px", "as it starts");
});

test("#87872: one mark at the foot, gone with the engine", async () => {
  const p = await page();
  assert.equal(p.marks.length, 1);
  const again = p.mod.startViewport();
  assert.equal(p.marks.length, 2);
  again();
  assert.equal(p.marks.length, 1);
  stopLast();
  stopLast = null;
  assert.equal(p.marks.length, 0);
});

test("#59804: a turn that leaves the page at the upright height is clamped; turned back, it is whole", async () => {
  const p = await ipad({ innerWidth: 1032, innerHeight: 1376, page: 1376 });
  p.win.innerWidth = 1376;
  p.win.innerHeight = 1032;
  p.vv.height = 1032;
  p.fire("orientationchange");
  p.resize();
  p.frame();
  clampedTo(p, "1032px", "on its side");
  p.win.innerWidth = 1032;
  p.win.innerHeight = 1376;
  p.vv.height = 1376;
  p.fire("orientationchange");
  p.resize();
  p.frame();
  clampedTo(p, "", "upright again");
});

test("#59804: the app come back to: a height WebKit says late, with no event, is found by the last check (900ms), a field's focus never cancelling it", async () => {
  for (const said of ["visibilitychange", "pageshow", "focus"]) {
    const p = await ipad();
    p.fire(said);
    p.frame();
    // iOS hands the focus back to the composer: its own checks take none of these away.
    p.focus(p.field());
    p.frame();
    await sleep(600);
    p.frame();
    clampedTo(p, "", `${said}: whole so far`);
    p.pageH(1376);
    await sleep(360);
    p.frame();
    clampedTo(p, "1032px", `${said}: found with nothing said, the field focused (no keys: the viewport is the whole window)`);
  }
});

test("#59804: a pan the app is come back to with is put back at the top, once for each check, never in a loop", async () => {
  const p = await ipad();
  p.vv.offsetTop = 24;
  const from = p.win.scrolled;
  p.fire("focus");
  p.frame();
  assert.equal(p.win.scrolled - from, 1, "put back");
  // A pan that stays says a scroll each time: not answered with another.
  for (let i = 0; i < 10; i++) {
    p.panned();
    p.frame();
  }
  assert.equal(p.win.scrolled - from, 1, "no loop");
  clampedTo(p, "", "nothing written for a pan alone");
  await sleep(150);
  p.frame();
  assert.equal(p.win.scrolled - from, 2, "tried again at the next check");
  p.vv.offsetTop = 0;
  p.panned();
  p.frame();
  assert.equal(p.win.scrolled - from, 2);
  // A field's pan (its keys on their way) and a zoom's are left alone.
  p.focus(p.field());
  p.vv.offsetTop = 40;
  p.panned();
  p.frame();
  assert.equal(p.win.scrolled - from, 2, "a field focused: WebKit's own pan to it");
  p.blur();
  p.vv.scale = 2;
  p.panned();
  p.frame();
  assert.equal(p.win.scrolled - from, 2, "zoomed in");
});

test("#59804: a window made shorter at the same width (1032 -> 780, no field) lowers the height at rest: exact keyboard heights after", async () => {
  for (const late of [false, true]) {
    const p = await ipad();
    p.win.innerHeight = 780;
    p.vv.height = 780;
    // `late`: the page still as tall as before the window was made shorter.
    if (!late) p.pageH(780);
    p.fire("resize");
    p.frame();
    clampedTo(p, late ? "780px" : "", `late ${late}: the shorter window`);
    // A field focused with no keys: none told (the old height at rest, or the page's, would have read 252px of them).
    p.focus(p.field());
    p.frame();
    p.resize();
    p.frame();
    clampedTo(p, late ? "780px" : "", `late ${late}: a field, no keys`);
    p.vv.height = 380;
    p.resize();
    p.frame();
    assert.ok(p.kb(), `late ${late}: the keys`);
    assert.equal(p.prop("--app-h"), "380px");
    assert.equal(p.prop("--kb"), late ? "652px" : "400px", "from the page's own foot, where what is fixed stands");
    p.blur();
    p.vv.height = 780;
    p.resize();
    p.frame();
    clampedTo(p, late ? "780px" : "", `late ${late}: the keys gone`);
    // Made taller again.
    p.win.innerHeight = 1032;
    p.vv.height = 1032;
    p.pageH(1032);
    p.fire("resize");
    p.frame();
    clampedTo(p, "", `late ${late}: whole again`);
  }
});

test("#59804: clamped, an iPad's Shortcuts Bar is still a bar, and a small step of the viewport under a field is no new clamp", async () => {
  const p = await ipad();
  p.pageH(1376);
  p.fire("focus");
  p.frame();
  clampedTo(p, "1032px", "clamped");
  p.focus(p.field());
  p.vv.height = 1032 - 20;
  p.resize();
  p.frame();
  clampedTo(p, "1032px", "20px: the keys' first frame, or rounding");
  p.vv.height = 1032 - 55;
  p.resize();
  p.frame();
  assert.ok(p.root.hasAttribute("data-u-kb-bar") && !p.kb(), "a bar, not the keyboard");
  assert.equal(p.prop("--app-h"), "977px");
});

test("#59804: iOS closing the keys without a word (window, viewport short; the page whole) is never clamped to the keys' height", async () => {
  const p = await page({ screen: [390, 844] });
  p.focus(p.field());
  p.win.innerHeight = 508;
  p.win.layoutH = 844;
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  p.blur();
  p.frame();
  await sleep(450);
  p.frame();
  clampedTo(p, "", "taken off once stale");
  p.fire("focus");
  p.frame();
  clampedTo(p, "", "come back to, still saying it");
  // Said at last: whole; and a real, shorter window after that is seen as one.
  p.win.innerHeight = 844;
  p.vv.height = 844;
  p.resize();
  p.frame();
  clampedTo(p, "", "whole");
});

test("#59804: the native keys on their way out never clamp the shell to what WebKit still shows", async () => {
  const p = await page({ native: true });
  p.focus(p.field());
  p.inset(336, { duration: 250 });
  p.vv.height = 508;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  p.blur();
  p.inset(0, { duration: 250 });
  p.resize();
  p.frame();
  clampedTo(p, "", "whole at once");
  await sleep(700);
  p.resize();
  p.frame();
  clampedTo(p, "", "and once the hold is over, WebKit still behind");
});

test("#59804: a phone's page that fills its screen is right, a window said 59px short of it is not; an iPad's is clamped", async () => {
  // All of the screen, and all under the status bar (no style asked for it: 812 of 874).
  for (const [tall, screen] of [
    [844, [390, 844]],
    [812, [402, 874]],
  ]) {
    const p = await page({ innerHeight: tall, screen });
    p.win.layoutH = tall;
    for (const h of [tall - 59, tall - 336]) {
      p.win.innerHeight = h;
      p.vv.height = h;
      p.fire("resize");
      p.frame();
      clampedTo(p, "", `a phone's home-screen app, ${h} of ${tall}`);
    }
    // On its side with the page left upright: too tall, and clamped.
    p.win.innerWidth = tall;
    p.win.innerHeight = 390;
    p.vv.height = 390;
    p.fire("orientationchange");
    p.frame();
    clampedTo(p, "390px", "a phone turned, its page left upright");
  }
  const q = await ipad({ innerWidth: 1032, innerHeight: 1376, page: 1376 });
  q.win.innerHeight = 900;
  q.vv.height = 900;
  q.fire("resize");
  q.frame();
  clampedTo(q, "900px", "an iPad's window can be less than its screen");
});

test("#59804 P1-1: a window made shorter with the composer focused is clamped once it lets go, and stays so", async () => {
  // 252px, told as the keys while the field is focused, and 20px, told as nothing at all.
  for (const h of [780, 1012]) {
    const p = await ipad();
    p.focus(p.field());
    p.win.innerHeight = h;
    p.vv.height = h;
    p.fire("resize");
    p.frame();
    p.blur();
    p.frame();
    await sleep(480);
    p.frame();
    clampedTo(p, `${h}px`, `${h}: let go`);
    for (const said of ["resize", "pageshow", "focus"]) {
      p.fire(said);
      p.frame();
      clampedTo(p, `${h}px`, `${h}: ${said}`);
    }
    p.pageH(h);
    p.fire("resize");
    p.frame();
    clampedTo(p, "", `${h}: the page caught up`);
  }
});

test("#59804 P1-1: come back to with the page and the window both stale (1376, 1032 seen), the composer focused: clamped once it lets go", async () => {
  // The whole screen, and half of it (upright itself, on a screen on its side).
  for (const [innerWidth, screen] of [
    [1376, [1032, 1376]],
    [688, [1032, 1376, "landscape-primary"]],
  ]) {
    const p = await ipad({ innerWidth, screen });
    p.focus(p.field());
    p.frame();
    p.pageH(1376);
    p.win.innerHeight = 1376;
    p.fire("pageshow");
    p.frame();
    assert.equal(p.prop("--app-h"), "1032px", `${innerWidth}: what can be seen, the field focused`);
    p.blur();
    p.frame();
    // Before the app's last check: let go of alone, not by being come back to.
    await sleep(480);
    p.frame();
    clampedTo(p, "1032px", `${innerWidth}: let go: a window taller than its screen is stale, not short by the keys`);
    await sleep(500);
    p.frame();
    clampedTo(p, "1032px", `${innerWidth}: and at the last check`);
  }
});

test("#59804 P1-1: clamped already, then made shorter with the composer focused: never left at the height before", async () => {
  const p = await ipad();
  p.pageH(1376);
  p.fire("focus");
  p.frame();
  clampedTo(p, "1032px", "clamped");
  p.focus(p.field());
  p.win.innerHeight = 780;
  p.vv.height = 780;
  p.fire("resize");
  p.frame();
  assert.equal(p.prop("--app-h"), "780px", "the field focused");
  p.blur();
  p.frame();
  await sleep(480);
  p.frame();
  clampedTo(p, "780px", "let go");
});

test("#59804 P1-1: made shorter with the focus in a frame: clamped at once", async () => {
  const p = await ipad();
  p.focus({ tagName: "IFRAME", matches: () => false, closest: () => null });
  p.frame();
  p.win.innerHeight = 780;
  p.vv.height = 780;
  p.fire("resize");
  p.frame();
  clampedTo(p, "780px", "the frame focused");
  p.blur();
  p.frame();
  clampedTo(p, "780px", "let go");
});

test("#59804 P1-1: the keys closed without a word over a clamped page leave the clamp; the app come back to lets go of their height", async () => {
  const p = await ipad();
  p.pageH(1376);
  p.fire("focus");
  p.frame();
  p.focus(p.field());
  p.vv.height = 632;
  p.resize();
  p.frame();
  assert.ok(p.kb(), "the keys");
  assert.equal(p.prop("--kb"), "744px");
  p.blur();
  p.frame();
  await sleep(1000);
  p.frame();
  clampedTo(p, "1032px", "the window's height, not the keys'");
  // Still the same once the app is come back to: no longer taken for the keys'.
  p.fire("pageshow");
  p.frame();
  clampedTo(p, "632px", "come back to");
  p.vv.height = 1032;
  p.resize();
  p.frame();
  clampedTo(p, "1032px", "said at last");
});

test("#59804 P2-1: the visual viewport alone a little short of its window (iOS's misreading) leaves no strip at the foot", async () => {
  const phone = { innerHeight: 714, screen: [390, 844] };
  // As the app starts, and said after.
  for (const [what, opts, h] of [
    ["an iPhone's tab, 24px", phone, 690],
    ["an iPad, 24px", { innerHeight: 1032, innerWidth: 1376, screen: [1032, 1376] }, 1008],
    ["64px", phone, 650],
  ]) {
    const p = await page(opts);
    p.vv.height = h;
    p.resize();
    p.frame();
    clampedTo(p, "", what);
    p.mod.startViewport()();
    clampedTo(p, "", `${what}, as it starts`);
  }
  const far = await page(phone);
  far.vv.height = 649;
  far.resize();
  far.frame();
  clampedTo(far, "649px", "65px: more than it misreads");
  // An iPad's sidebar has a foot, 61px tall: 32px at most.
  for (const [h, appH] of [
    [1000, ""],
    [999, "999px"],
    [971, "971px"],
    [968, "968px"],
  ]) {
    const t = await ipad();
    t.vv.height = h;
    t.resize();
    t.frame();
    clampedTo(t, appH, `an iPad, ${1032 - h}px`);
  }
  // Left short as the keys go.
  const p = await page(phone);
  p.focus(p.field());
  p.vv.height = 400;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  p.blur();
  p.vv.height = 694;
  p.resize();
  p.frame();
  clampedTo(p, "", "20px left after the keys");
  // Gone without a word at 600, then said at 655.
  const q = await page(phone);
  q.focus(q.field());
  q.vv.height = 600;
  q.resize();
  q.frame();
  q.blur();
  q.frame();
  await sleep(480);
  q.frame();
  clampedTo(q, "", "gone without a word");
  q.vv.height = 655;
  q.resize();
  q.frame();
  clampedTo(q, "", "then 59px short");
});

test("#59804 Review 2 Minor 1: a field let go of in a frame (the window given the focus back) is not the app come back to: the keys' height still forgotten", async () => {
  for (const [what, make, keysAt] of [
    ["an iPad", () => ipad(), 632],
    ["an iPhone's tab", () => page({ innerHeight: 714, screen: [390, 844] }), 378],
  ]) {
    const p = await make();
    p.focus({ tagName: "IFRAME", matches: () => false, closest: () => null });
    p.vv.height = keysAt;
    p.resize();
    p.frame();
    clampedTo(p, "", `${what}: the keys up for a field in the frame`);
    // Tapped out of: the frame lets go, the window has the focus, the keys still going.
    p.doc.activeElement = p.doc.body;
    p.fire("focus");
    p.frame();
    clampedTo(p, "", `${what}: let go`);
    await sleep(950);
    p.frame();
    clampedTo(p, "", `${what}: nor at the last check`);
    // Once: the app come back to after that is one.
    p.fire("focus");
    p.frame();
    clampedTo(p, `${keysAt}px`, `${what}: come back to, still saying it`);
  }
});

test("#59804 Review 2 Minor 2: a page too tall and a visual viewport a little short: clamped to the window, no strip at its foot", async () => {
  for (const tall of [1376, 1034]) {
    const p = await ipad();
    p.pageH(tall);
    p.vv.height = 1008;
    p.fire("resize");
    p.frame();
    clampedTo(p, "1032px", `page ${tall}, 24px short`);
    p.vv.height = 1000;
    p.fire("resize");
    p.frame();
    clampedTo(p, "1032px", `page ${tall}, 32px short`);
    p.vv.height = 999;
    p.fire("resize");
    p.frame();
    clampedTo(p, "999px", `page ${tall}, 33px short: more than iOS misreads`);
  }
});

test("#59804 Review 2 Minor 5: made shorter with a field focused, the window and the page both stale: clamped at the window's next resize", async () => {
  const p = await ipad();
  p.focus(p.field());
  p.vv.height = 780;
  p.resize();
  p.frame();
  p.blur();
  p.frame();
  await sleep(480);
  p.frame();
  clampedTo(p, "", "let go: it reads as keys gone without a word");
  // The visual viewport saying the same again tells nothing new.
  p.resize();
  p.frame();
  clampedTo(p, "", "the viewport's own resize");
  p.fire("resize");
  p.frame();
  clampedTo(p, "780px", "the window's resize, no field focused");
});

test("#59804 Minor 1: a pinch zoom writes nothing, from its first step on; a clamp stays as it was through one", async () => {
  const d = await page({ innerHeight: 900, innerWidth: 1440, touch: false });
  const w = d.root.writes;
  for (const scale of [1.004, 1.5, 3, 1.004, 1]) {
    d.vv.scale = scale;
    d.vv.height = 900 / scale;
    d.resize();
    d.frame();
    clampedTo(d, "", `scale ${scale}`);
  }
  assert.equal(d.root.writes - w, 0, "nothing written");
  // iOS says the window's height at the zoom too.
  const p = await ipad();
  p.pageH(1376);
  for (const scale of [1, 1.004, 1.5, 1]) {
    p.vv.scale = scale;
    p.vv.height = 1032 / scale;
    p.win.innerHeight = 1032 / scale;
    p.fire("resize");
    p.frame();
    clampedTo(p, "1032px", `clamped, scale ${scale}`);
  }
});

test("#59804 Minor 2: what is fixed alone left too tall: --kb is from its foot, where what is fixed stands", async () => {
  const p = await ipad();
  p.win.fixedH = 1376;
  p.fire("resize");
  p.frame();
  clampedTo(p, "1032px", "clamped");
  p.focus(p.field());
  p.vv.height = 600;
  p.resize();
  p.frame();
  assert.ok(p.kb());
  assert.equal(p.prop("--app-h"), "600px");
  assert.equal(p.prop("--kb"), "776px", "1376 - 600");
});

test("#90616: Safari's pan under the keys moves the foot's mark and the root's top alike: --kb is no shorter for it", async () => {
  for (const [what, fixedH, foot] of [
    ["the page whole", undefined, 1032],
    ["#59804: what is fixed alone left too tall", 1376, 1376],
  ]) {
    const p = await ipad();
    p.win.fixedH = fixedH;
    p.fire("resize");
    p.frame();
    p.focus(p.field());
    p.vv.height = 600;
    p.resize();
    p.frame();
    assert.equal(p.prop("--kb"), `${foot - 600}px`, `${what}: before the pan`);
    p.win.pan = p.vv.offsetTop = 200;
    p.panned();
    p.frame();
    assert.deepEqual([p.prop("--vv-top"), p.prop("--app-h"), p.prop("--kb")], ["200px", "600px", `${foot - 200 - 600}px`], `${what}: panned, what is left under the shell`);
    p.win.pan = p.vv.offsetTop = 0;
    p.panned();
    p.frame();
    assert.equal(p.prop("--kb"), `${foot - 600}px`, `${what}: put back`);
  }
});

test("#59804: a desktop: focus and blur still read no layout, and a window's resize or focus writes nothing", async () => {
  const p = await page({ innerHeight: 900, innerWidth: 1440, touch: false });
  const w = p.root.writes;
  p.fire("focus");
  p.win.innerHeight = 700;
  p.vv.height = 700;
  p.fire("resize");
  p.frame();
  await sleep(950);
  p.frame();
  const l = p.root.layoutReads;
  p.focus(p.field());
  p.frame();
  p.blur();
  await sleep(470);
  p.frame();
  assert.equal(p.root.layoutReads - l, 0, "no layout read for a field");
  assert.equal(p.root.writes - w, 0, "nothing written");
});

/** An iPad held on its side (its home-screen app the whole 1376x1032 screen), and what Safari 27.3 adds to its height. */
const onItsSide = (more = {}) => ipad({ screen: [1032, 1376, "landscape-primary"], ...more });
const GROWN = 442;
/** The window, the page and the visual viewport said `by` taller than they are (`vv`: the visual viewport with them). */
function grow(p, by, { vv = true, at = 1032 } = {}) {
  p.win.innerHeight = at + by;
  p.vv.height = vv ? at + by : at;
  p.pageH(at + by);
}

test("#80069: Safari 27.3 grows it all past the screen under a focused field: the shell on the screen, no keys read, nothing slid", async () => {
  for (const [what, opts, screenH] of [
    ["on its side", {}, 1032],
    ["upright", { innerWidth: 1032, innerHeight: 1376, page: 1376, screen: [1032, 1376, "portrait-primary"] }, 1376],
    ["the native app", { native: true }, 1032],
    ["a phone", { innerWidth: 390, innerHeight: 844, page: 844, screen: [390, 844, "portrait-primary"] }, 844],
  ]) {
    // The visual viewport grown with the rest, or the one height still right.
    for (const vv of [true, false]) {
      const say = `${what}, visual viewport ${vv ? "grown" : "right"}`;
      const p = await onItsSide({ foot: [1], ...opts });
      clampedTo(p, "", `${say}: at rest`);
      p.focus(p.field());
      grow(p, GROWN, { vv, at: screenH });
      p.resize();
      p.fire("resize");
      p.frame();
      clampedTo(p, `${screenH}px`, `${say}: focused`);
      // Let go of, the heights still grown: past every check, and the stale one.
      p.blur();
      p.frame();
      await sleep(480);
      p.frame();
      clampedTo(p, `${screenH}px`, `${say}: let go`);
      p.focus(p.field());
      p.frame();
      clampedTo(p, `${screenH}px`, `${say}: focused again`);
      // Right again, the field focused: the height at rest was never the grown one, so what went is no keyboard.
      grow(p, 0, { at: screenH });
      p.resize();
      p.fire("resize");
      p.frame();
      clampedTo(p, "", `${say}: right again`);
      assert.equal(p.feet[0].anims.length, 0, `${say}: nothing slid`);
    }
  }
});

test("#80069: grown with no resize said, the focus alone finds it; with the heights right it still reads no layout", async () => {
  const p = await onItsSide();
  const l = p.root.layoutReads;
  p.focus(p.field());
  p.frame();
  assert.equal(p.root.layoutReads - l, 0, "a focus reads no layout");
  grow(p, GROWN);
  await sleep(140);
  p.frame();
  clampedTo(p, "1032px", "found as the focus settles");
});

test("#80069: grown as the app starts, or as it is turned: the screen's height, and the window's own once it is said", async () => {
  const p = await onItsSide({ innerHeight: 1032 + GROWN, page: 1032 + GROWN });
  clampedTo(p, "1032px", "as it starts");
  p.focus(p.field());
  grow(p, 0);
  p.fire("resize");
  p.frame();
  clampedTo(p, "", "right again under a field: no keys");
  // Turned upright, never seen so before: grown there too.
  p.doc.activeElement = p.doc.body;
  p.win.innerWidth = 1032;
  globalThis.screen.orientation.type = "portrait-primary";
  grow(p, GROWN, { at: 1376 });
  p.fire("orientationchange");
  p.frame();
  clampedTo(p, "1376px", "turned");
});

test("#80069: under a status bar the shell is the window's height as last seen at rest, not the whole screen's", async () => {
  const p = await onItsSide({ innerHeight: 1000, page: 1000 });
  p.focus(p.field());
  grow(p, GROWN, { at: 1000 });
  p.resize();
  p.frame();
  clampedTo(p, "1000px", "grown");
});

test("#80069: the keys, and the Shortcuts Bar, are still told over a page grown past the screen", async () => {
  const p = await onItsSide();
  p.focus(p.field());
  grow(p, GROWN);
  p.vv.height = 1032 - 55;
  p.resize();
  p.frame();
  assert.ok(!p.kb() && p.root.hasAttribute("data-u-kb-bar"), "55px is a bar, never the keyboard");
  assert.equal(p.prop("--app-h"), "977px");
  assert.equal(p.prop("--kb"), `${GROWN + 55}px`, "from the grown page's foot, where what is fixed stands");
  p.vv.height = 600;
  p.resize();
  p.frame();
  assert.ok(p.kb(), "the keys");
  assert.equal(p.prop("--app-h"), "600px");
  // The native app's, over a web view grown under them.
  const n = await onItsSide({ native: true });
  n.focus(n.field());
  grow(n, GROWN);
  n.inset(400);
  n.frame();
  assert.equal(n.root.dataset.uKb, "native");
  assert.equal(n.prop("--app-h"), "632px");
});

test("#80069: a grown page panned to its foot under the field is put back at its top, once; a pan with the keys up is not", async () => {
  const p = await onItsSide();
  p.focus(p.field());
  grow(p, GROWN, { vv: false });
  p.vv.offsetTop = GROWN;
  const n = p.win.scrolled;
  p.panned();
  p.frame();
  clampedTo(p, "1032px", "panned");
  for (let i = 0; i < 4; i++) {
    p.panned();
    p.frame();
  }
  assert.equal(p.win.scrolled - n, 1, "once, never in a loop");
  p.vv.height = 600;
  p.resize();
  p.frame();
  assert.equal(p.win.scrolled - n, 1, "the keys' own pan is followed");
  assert.equal(p.prop("--vv-top"), `${GROWN}px`);
});

test("#80069: a window that can truly be taller than the screen said is never cut: a desktop's, a page zoomed out, one on a display beside it", async () => {
  for (const [what, opts] of [
    ["a desktop's second, upright display", { innerWidth: 1440, innerHeight: 2560, page: 2560, touch: false, screen: [1440, 900, "landscape-primary"] }],
    ["an iPad's tab at 75%", { innerWidth: 1835, innerHeight: 1240, page: 1240 }],
    // 1032 at 75% is 1376, the screen's other side.
    ["an iPad's tab at 75%, upright", { innerWidth: 1376, innerHeight: 1700, page: 1700, screen: [1032, 1376, "portrait-primary"] }],
    ["an iPad's window on a display beside it", { innerWidth: 1000, innerHeight: 1300, page: 1300 }],
  ]) {
    const p = await onItsSide(opts);
    const w = p.root.writes;
    for (const said of ["resize", "focus", "pageshow"]) {
      p.fire(said);
      p.frame();
    }
    p.focus(p.field());
    p.frame();
    p.blur();
    p.frame();
    await sleep(480);
    p.frame();
    clampedTo(p, "", what);
    assert.equal(p.root.writes - w, 0, `${what}: nothing written`);
  }
});

test("#80069: an iPad's window shorter or narrower than its screen (Stage Manager, Split View) keeps its own height", async () => {
  for (const [innerWidth, innerHeight] of [
    [1376, 780],
    [688, 1032],
    [900, 700],
  ]) {
    const p = await onItsSide({ innerWidth, innerHeight, page: innerHeight });
    p.focus(p.field());
    p.fire("resize");
    p.frame();
    clampedTo(p, "", `${innerWidth}x${innerHeight}: focused`);
    p.vv.height = innerHeight - 400;
    p.resize();
    p.frame();
    assert.ok(p.kb());
    assert.equal(p.prop("--app-h"), `${innerHeight - 400}px`, `${innerWidth}x${innerHeight}: the keys`);
    assert.equal(p.prop("--kb"), "400px");
  }
});
