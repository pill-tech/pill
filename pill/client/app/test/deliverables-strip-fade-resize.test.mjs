// `itm_01MAD27XC9MN7VNYA0X23YXC4H`: a strip's far-end and near-end fades (`data-more`, `data-scrolled`, ChromeTools.tsx
// `watchScrollEnds`) went stale when a tool changed width with no node added or taken: a late web font's reflow (the
// Font tool 67.87px -> 79.15px about a second after a document opened, the strip 1433px -> 1444px wide with the same
// 23 children, scrolled to 99 of 110 and no far fade) and a tool's words changing in place (a longer font name under
// the caret). The strip was watched for its scroll, its own size and its children coming and going, never for one of
// its tools growing. Checked here:
//
//   - the rules, with stand-in observers: every tool's box is watched; a tool's growth or its words changing marks the
//     ends again with no scroll and no child added; a tool that comes is watched, one that goes is let go; a boxless
//     (`display: contents`) child's own children are watched in its place; the cleanup lets go of everything;
//   - in a real headless Chrome (CHROME), the function itself on a strip styled as the app's: a nested tool's size
//     changing by style alone (no mutation the old watch heard) and its words changing, left to right and right to left,
//     a tool added later and then grown, and no ResizeObserver loop.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadMany } from "./ts.mjs";
import { evalInSession } from "./browser.mjs";

const [tools] = await loadMany(["deliverables/ChromeTools"], {
  "solid-js": "const Show = () => null;",
  "@solidjs/web": "const Portal = () => null; const isServer = false;",
  "../ui": "const Ic = () => null;",
  "./hostContext": "const useDeliverableHost = () => null;",
});
const { watchScrollEnds } = tools;
const { stripEnds, watchStripBoxes } = (await loadMany(["kit/stripBoxes"]))[0];

// ------------------------------------------------------------------------------------------------ the rules

/** An element as the watch reads it: a box with children, a display, and the attributes it marks. */
function el(display = "flex", children = []) {
  const node = {
    display,
    children,
    attrs: new Set(),
    listeners: new Map(),
    scrollLeft: 0,
    scrollWidth: 0,
    clientWidth: 0,
    toggleAttribute(name, on) {
      on ? this.attrs.add(name) : this.attrs.delete(name);
    },
    addEventListener(type, fn) {
      this.listeners.set(type, fn);
    },
    removeEventListener(type, fn) {
      if (this.listeners.get(type) === fn) this.listeners.delete(type);
    },
  };
  return node;
}

/** Stand-in observers and computed style, installed for one test; what each was asked kept to be read back. */
function stage() {
  const ros = [];
  const mos = [];
  const saved = { ResizeObserver: globalThis.ResizeObserver, MutationObserver: globalThis.MutationObserver, getComputedStyle: globalThis.getComputedStyle };
  globalThis.ResizeObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.targets = new Set();
      this.boxes = new Map();
      this.disconnected = false;
      ros.push(this);
    }
    observe(t, options) {
      this.targets.add(t);
      this.boxes.set(t, options?.box ?? "content-box");
    }
    unobserve(t) {
      this.targets.delete(t);
    }
    disconnect() {
      this.targets.clear();
      this.disconnected = true;
    }
    /** The browser saying `t` changed size: only a watched box is ever said. */
    resized(t) {
      if (this.targets.has(t)) this.cb([{ target: t }], this);
    }
  };
  globalThis.MutationObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.options = null;
      this.disconnected = false;
      mos.push(this);
    }
    observe(_t, options) {
      this.options = options;
    }
    disconnect() {
      this.disconnected = true;
    }
    fire(records) {
      if (!this.disconnected) this.cb(records, this);
    }
  };
  globalThis.getComputedStyle = (e) => ({ display: e.display });
  const restore = () => Object.assign(globalThis, saved);
  return { ros, mos, restore };
}

describe("watchScrollEnds: the rules", () => {
  let s;
  const run = (fn) => {
    s = stage();
    try {
      fn();
    } finally {
      s.restore();
    }
  };

  test("a tool growing in place marks the far end, with no scroll and no child added", () =>
    run(() => {
      const font = el("inline-flex");
      const row = el("flex", [el(), font, el()]);
      Object.assign(row, { clientWidth: 1334, scrollWidth: 1433, scrollLeft: 99 });
      const stop = watchScrollEnds(row);
      const [ro] = s.ros;
      assert.ok(!row.attrs.has("data-more"), "at the end: no far fade");
      assert.ok(row.attrs.has("data-scrolled"));
      for (const c of row.children) assert.ok(ro.targets.has(c), "every tool's box is watched");
      for (const c of row.children) assert.equal(ro.boxes.get(c), "border-box", "its border box: a padding or border changing is heard too");
      assert.ok(ro.targets.has(row), "and the strip's own");
      // The late font: the Font tool 67.87px -> 79.15px, the strip 1433px -> 1444px, the same children.
      row.scrollWidth = 1444;
      ro.resized(font);
      assert.ok(row.attrs.has("data-more"), "the far fade, once the tool grew");
      assert.ok(row.attrs.has("data-scrolled"), "the near one kept");
      stop();
    }));

  test("a tool's words changing in place (characterData) mark the ends again", () =>
    run(() => {
      const row = el("flex", [el(), el()]);
      Object.assign(row, { clientWidth: 300, scrollWidth: 300, scrollLeft: 0 });
      const stop = watchScrollEnds(row);
      const [mo] = s.mos;
      assert.equal(mo.options.characterData, true, "a tool's words are heard");
      assert.equal(mo.options.subtree, true);
      assert.ok(!row.attrs.has("data-more"));
      row.scrollWidth = 336;
      mo.fire([{ type: "characterData", target: {} }]);
      assert.ok(row.attrs.has("data-more"));
      assert.ok(!row.attrs.has("data-scrolled"));
      stop();
    }));

  test("a tool that comes is watched; one that goes is let go; nested changes never resync the boxes", () =>
    run(() => {
      const a = el();
      const b = el();
      const row = el("flex", [a, b]);
      const stop = watchScrollEnds(row);
      const [ro] = s.ros;
      const [mo] = s.mos;
      const c = el();
      row.children = [a, c];
      mo.fire([{ type: "childList", target: row }]);
      assert.ok(ro.targets.has(c), "the new tool is watched");
      assert.ok(!ro.targets.has(b), "the one that left is let go");
      assert.ok(ro.targets.has(a));
      assert.equal(ro.targets.size, 3, "the strip and its two tools, nothing kept from before");
      // A child of a tool coming or going (a group's member): the tool's own box stands for it already.
      let reads = 0;
      const gcs = globalThis.getComputedStyle;
      globalThis.getComputedStyle = (e) => (reads++, gcs(e));
      mo.fire([{ type: "childList", target: a }]);
      assert.equal(reads, 0, "a nested change reads no style");
      globalThis.getComputedStyle = gcs;
      // A removed tool resizing is never heard again.
      row.scrollWidth = 999;
      row.clientWidth = 10;
      row.attrs.clear();
      ro.resized(b);
      assert.ok(!row.attrs.has("data-more"), "a tool that left says nothing");
      stop();
    }));

  test("a boxless (display: contents) child's own children are watched in its place, and its changes resync", () =>
    run(() => {
      const inner = el();
      const wrap = el("contents", [inner]);
      const row = el("flex", [el(), wrap]);
      const stop = watchScrollEnds(row);
      const [ro] = s.ros;
      const [mo] = s.mos;
      assert.ok(ro.targets.has(inner), "its child is watched");
      assert.ok(!ro.targets.has(wrap), "it has no box to watch");
      const late = el();
      wrap.children = [inner, late];
      mo.fire([{ type: "childList", target: wrap }]);
      assert.ok(ro.targets.has(late), "a child that comes into it is watched");
      stop();
    }));

  test("the cleanup lets go of the scroll, every box and the mutations", () =>
    run(() => {
      const row = el("flex", [el(), el(), el()]);
      const stop = watchScrollEnds(row);
      const [ro] = s.ros;
      const [mo] = s.mos;
      assert.ok(row.listeners.has("scroll"));
      stop();
      assert.ok(!row.listeners.has("scroll"), "scroll listener off");
      assert.ok(ro.disconnected && ro.targets.size === 0, "no box watched");
      assert.ok(mo.disconnected, "no mutation heard");
    }));

  test("with no observers at all (an old engine) it still marks the ends and cleans up", () =>
    run(() => {
      delete globalThis.ResizeObserver;
      delete globalThis.MutationObserver;
      const row = el("flex", [el()]);
      Object.assign(row, { clientWidth: 100, scrollWidth: 200, scrollLeft: 0 });
      const stop = watchScrollEnds(row);
      assert.ok(row.attrs.has("data-more"));
      stop();
      assert.ok(!row.listeners.has("scroll"));
    }));
});

// ------------------------------------------------------------------------------------------------ in Chrome

const skip = !process.env.CHROME && "CHROME is not set";

/** A headless Chrome on one blank page, spoken to over its debugging protocol. */
async function openChrome() {
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(process.env.CHROME, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, close, said };
}

/** A strip as the app styles one (deliverables.css `[data-strip]`): one line, scrolled sideways, its tools never shrunk. */
const PAGE = `
document.head.innerHTML = '<style>' +
  'body{margin:0;font:14px/1 sans-serif}' +
  '.strip{display:flex;flex-wrap:nowrap;overflow-x:auto;overflow-y:hidden;width:300px;contain:inline-size;min-width:0;scrollbar-width:none}' +
  '.strip>*{flex:none}' +
  '.tool{display:inline-flex;height:28px;padding:0 6px}' +
  '.group{display:flex;gap:2px}' +
  '</style>';
window.__loops = [];
addEventListener("error", (e) => window.__loops.push(String(e.message)));
window.watchStripBoxes = ${watchStripBoxes.toString()};
window.stripEnds = ${stripEnds.toString()};
window.watchScrollEnds = ${watchScrollEnds.toString()};
window.frames2 = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0))));
window.mount = (dir) => {
  document.body.innerHTML = '';
  const row = document.createElement('div');
  row.className = 'strip';
  row.dir = dir;
  for (let i = 0; i < 6; i++) {
    const g = document.createElement('div');
    g.className = 'group';
    const t = document.createElement('span');
    t.className = 'tool';
    t.style.width = '50px';
    const label = document.createElement('span');
    label.textContent = 'T' + i;
    t.append(label);
    g.append(t);
    row.append(g);
  }
  document.body.append(row);
  window.row = row;
  window.stop = watchScrollEnds(row);
};
/** Scrolled to the very far end, in either direction of writing. */
window.toEnd = () => { const max = row.scrollWidth - row.clientWidth; row.scrollLeft = row.dir === 'rtl' ? -max : max; };
window.marks = () => ({ more: row.hasAttribute('data-more'), scrolled: row.hasAttribute('data-scrolled'), sw: row.scrollWidth, cw: row.clientWidth, at: row.scrollLeft });
true;
`;

describe("watchScrollEnds in Chrome", { skip }, () => {
  let b;
  before(async () => {
    b = await openChrome();
    assert.equal(await b.run(PAGE), true);
  });
  after(async () => b?.close());

  for (const dir of ["ltr", "rtl"]) {
    test(`${dir}: a nested tool resized by style alone (a font's reflow) brings the far fade back at the end`, async () => {
      const m = await b.run(`(async () => { mount(${JSON.stringify(dir)}); await frames2(); toEnd(); await frames2(); const before = marks();
        // Only a style on a nested tool: no child added, no words changed: the old watch heard nothing.
        row.children[2].firstChild.style.width = '80px'; await frames2(); return { before, after: marks() }; })()`);
      assert.ok(!m.before.more, `at the end: no far fade (${JSON.stringify(m.before)})`);
      assert.ok(m.before.scrolled, "the near one");
      assert.equal(m.after.sw, m.before.sw + 30, "the strip grew with its tool");
      assert.ok(m.after.more, `the far fade, once the tool grew (${JSON.stringify(m.after)})`);
      assert.ok(m.after.scrolled, "the near fade kept");
    });

    test(`${dir}: a tool's words changing in place (a longer font name) bring the far fade back at the end`, async () => {
      const m = await b.run(`(async () => { mount(${JSON.stringify(dir)}); const t = row.children[3].firstChild; t.style.width = ''; await frames2(); toEnd(); await frames2(); const before = marks();
        t.firstChild.firstChild.data = 'A much longer font name'; await frames2(); return { before, after: marks() }; })()`);
      assert.ok(!m.before.more, `at the end: no far fade (${JSON.stringify(m.before)})`);
      assert.ok(m.after.sw > m.before.sw, "the strip grew with the words");
      assert.ok(m.after.more, `the far fade (${JSON.stringify(m.after)})`);
    });
  }

  test("a tool's own padding growing (its border box alone: its content box unchanged) brings the far fade back", async () => {
    const m = await b.run(`(async () => { mount('ltr'); await frames2(); toEnd(); await frames2(); const before = marks();
      const g = row.children[2];
      g.style.paddingInline = '15px'; await frames2(); return { before, after: marks() }; })()`);
    assert.ok(!m.before.more, JSON.stringify(m.before));
    assert.equal(m.after.sw, m.before.sw + 30, "the strip grew with the tool's padding");
    assert.ok(m.after.more, `the far fade (${JSON.stringify(m.after)})`);
  });

  test("a tool added later is watched: grown after it came, the far fade comes back", async () => {
    const m = await b.run(`(async () => { mount('ltr'); const t = document.createElement('span'); t.className = 'tool'; t.style.width = '40px'; row.append(t); await frames2(); toEnd(); await frames2(); const before = marks();
      t.style.width = '90px'; await frames2(); return { before, after: marks() }; })()`);
    assert.ok(!m.before.more, JSON.stringify(m.before));
    assert.ok(m.after.more, `the far fade (${JSON.stringify(m.after)})`);
  });

  test("a strip that fits: a tool growing past its width brings the far fade, at the start no near one", async () => {
    const m = await b.run(`(async () => { mount('ltr'); for (const g of [...row.children].slice(2)) g.remove(); await frames2(); const before = marks();
      row.children[0].firstChild.style.width = '260px'; await frames2(); return { before, after: marks() }; })()`);
    assert.ok(!m.before.more && !m.before.scrolled, JSON.stringify(m.before));
    assert.ok(m.after.more && !m.after.scrolled, JSON.stringify(m.after));
  });

  test("after the cleanup nothing is marked again; no ResizeObserver loop was ever said", async () => {
    const m = await b.run(`(async () => { mount('ltr'); await frames2(); toEnd(); await frames2(); stop(); row.removeAttribute('data-scrolled');
      row.children[1].firstChild.style.width = '120px'; await frames2(); return { after: marks(), loops: window.__loops }; })()`);
    assert.ok(!m.after.more && !m.after.scrolled, `untouched once stopped (${JSON.stringify(m.after)})`);
    assert.deepEqual(m.loops, [], "no ResizeObserver loop error");
    assert.deepEqual(b.said, [], "the page said no error");
  });
});
