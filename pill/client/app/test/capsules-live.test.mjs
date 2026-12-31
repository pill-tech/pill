// Capsules where the hub offers them (`feat:capsules`), in a real Chrome on a real hub: whatever becomes of
// a capsule on its way, what it was on its way to is on screen. Each of these once left something hidden until a reload
// (Review 1 and the audit, waves/active #55637). This Chrome draws in software, at up to seconds a frame, which the app
// takes for a device too slow for capsules: only what is about that has them drawn (`drawn`).
//
//   1. A yes to a proposed project: its place on the rail and the head of its Project setup discussion are both shown
//      in the end; so too with less motion, with the drawing taken away on the way, and with the graphics chip behind,
//      where no capsule is sent (capsule-behind).
//   2. The first sync: the app is on screen once it is over; so too in a browser that knows no `linear()` easing
//      (Safari before 17.2 throws at one), and with the drawing taken away. With less motion there is no capsule.
//   3. New project: a capsule picked from the icons after another icon is the one it is made with.
//   4. On a phone: with the keyboard up the capsule stands whole over the name typed onto it; and the first sync's comes
//      under its words, which stand at the top there.
//   5. What drawing takes is measured once the page is idle: one busy moment meanwhile turns no capsule off, and a
//      device as slow every time is shown pictures.
//   6. Where every frame takes most of a second, the ring on screen is soon still, and clean; whatever the hub says next,
//      it stays where it is, and all under it, until the sheet is shut. The next sheet has its icon alone. So too a proposal
//      card's as its name is typed, and a setup discussion's head as its project is given another; neither is drawn
//      again for anything else written there. And as this Chrome itself draws them, however long that takes it, the ring
//      is soon still.
//   7. The App lock, on the iPad and the phone it is for: an outcome's Shipped card is taken down as it engages, with the
//      one waiting after it; one that ships behind it is never drawn, focused or read aloud; none of them comes as it
//      opens, and the next to ship does.

import { test } from "node:test";
import assert from "node:assert/strict";
import { APP_UP, openApp } from "./browser.mjs";
import { TEAM } from "./np-team.mjs";
import { J, askOf, cmd, madeId, rows, sleep, waitFor } from "./asks-interactive-world.mjs";

// Software WebGL is WebGL here, the page's contexts are kept so a test can take them away, and nothing measures them.
const DRAWS = `(() => {
  for (const C of [HTMLCanvasElement, OffscreenCanvas]) {
    const own = C.prototype.getContext;
    C.prototype.getContext = function (kind, asked) {
      if (kind !== "webgl2") return own.call(this, kind, asked);
      if (globalThis.__noGl) return null;
      const gl = own.call(this, kind, { ...asked, failIfMajorPerformanceCaveat: false });
      if (gl) (globalThis.__gls ??= []).push(gl);
      return gl;
    };
  }
  globalThis.requestIdleCallback = () => 0;
  globalThis.__takeGl = () => { globalThis.__noGl = true; for (const gl of globalThis.__gls ?? []) gl.getExtension("WEBGL_lose_context")?.loseContext(); return (globalThis.__gls ?? []).length; };
})()`;
// Nothing is drawn, so each frame is in time whatever the machine; and the chip is done with it at once, or never (`BEHIND`).
const UNDRAWN = `(() => {
  const P = WebGL2RenderingContext.prototype;
  P.drawArrays = function () {};
  const own = P.getSyncParameter;
  P.getSyncParameter = function (s, what) { return what === this.SYNC_STATUS ? (globalThis.__behind ? this.UNSIGNALED : this.SIGNALED) : own.call(this, s, what); };
})()`;
/** The chip never gets done with what it is asked for; and each capsule that goes over the page is counted. */
const BEHIND = `(() => {
  globalThis.__behind = true;
  globalThis.__flown = 0;
  new MutationObserver((all) => { for (const m of all) for (const n of m.addedNodes) if (n.classList?.contains("cft-flight")) globalThis.__flown++; }).observe(document, { childList: true, subtree: true });
})()`;
const NO_LINEAR = `(() => {
  const says = CSS.supports;
  CSS.supports = (...a) => (a.join(" ").includes("linear(") ? false : says.apply(CSS, a));
  const own = Element.prototype.animate;
  Element.prototype.animate = function (frames, how) {
    if (/linear\\(/.test(String(how?.easing ?? ""))) throw new TypeError("an easing this browser does not know");
    return own.call(this, frames, how);
  };
})()`;

/** The app on a hub that offers capsules. `drawn`: they are drawn, for as long as this Chrome takes over it. */
async function opened(t, { less = false, drawn = false, also = "", width = 1440, height = 900 } = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "none,capsules" });
  const app = await openApp({ width, height, webgl: true, signal: t.signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `${DRAWS};${drawn ? "" : UNDRAWN};${also}` });
  if (less) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await app.send("Page.reload");
  await sleep(500);
  // Whole, as `openApp` has it: New project's hook comes with its own part.
  await app.until(`${APP_UP} && document.documentElement.hasAttribute("data-capsule")`, 30_000);
  return app;
}
const page = (ask) => `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`;
/** The keyboard up as iOS has it: the visual viewport `h` tall, said with its resize, the window and the page as they were. */
const keyboardUp = (h) => `(Object.defineProperty(visualViewport, "height", { configurable: true, get: () => ${h} }), Object.defineProperty(visualViewport, "offsetTop", { configurable: true, get: () => 0 }), visualViewport.dispatchEvent(new Event("resize")), true)`;
const AT_REST = `!document.querySelector(".cft-flight") && !document.querySelector("[data-away]")`;

test("a proposed project said yes to is on show, on the rail and in its setup discussion", { timeout: 300_000 }, async (t) => {
  for (const [how, opts, taken] of [["as it is", {}, false], ["with less motion", { less: true }, false], ["with the drawing taken away on the way", {}, true], ["with the graphics chip behind", { also: BEHIND }, false]]) {
    await t.test(how, async (t) => {
      const app = await opened(t, opts);
      try {
        const thread = madeId(cmd(app.hub, "thread.create", { title: "A home for the launch" }));
        const ask = askOf(cmd(app.hub, "project.propose", { name: "Harbour", context: "Three threads on it and nowhere they meet." }, thread));
        await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
        await app.until(`!!${page(ask.id)}?.querySelector(".aki-ps .cft-ring")`, 30_000);
        assert.ok(await app.run(`!!${page(ask.id)}.querySelector(".aki-icon .pic.cap")`), "the capsule it was given");
        await app.run(`${page(ask.id)}.querySelector(".akb .btn.pri").click()`);
        if (taken) {
          await app.until(`!!document.querySelector(".cft-flight")`, 20_000);
          assert.ok(await app.run(`__takeGl()`), "it was being drawn");
        }
        if (opts.also === BEHIND) assert.equal(await app.run(`globalThis.__flown`), 0, "none is sent");
        // Wherever the yes leaves the member: nothing is on its way any more, and its place on the rail is seen.
        const made = await waitFor("Harbour made", () => rows(app.hub, "project").find((p) => p.name === "Harbour"));
        const on = `document.querySelector('.rail button[data-project="${made.id}"] .pic.cap')`;
        await app.until(`!!${on}`, 20_000);
        await app.until(AT_REST, 30_000);
        await app.until(`getComputedStyle(${on}.parentElement).opacity === "1"`, 5_000);
        assert.ok(made.setup_thread, "it has a setup discussion");
        await app.run(`__pill.go({ project: ${J(made.id)}, screen: { kind: "thread", id: ${J(made.setup_thread)} } })`);
        await app.until(`document.querySelector(".th h1")?.textContent.trim() === "Project setup"`, 20_000);
        // With nothing left to draw it with there is no large one; else it is there, and seen.
        const head = `document.querySelector('.cft-setup[data-project="${made.id}"] > canvas')`;
        if (!taken) await app.until(`!!${head} && getComputedStyle(${head}).visibility === "visible"`, 20_000);
      } finally {
        await app.close();
      }
    });
  }
});

test("the app is on screen once the first sync is over", { timeout: 300_000 }, async (t) => {
  const seen = `document.documentElement.dataset.launch === undefined && !document.querySelector(".isg, .cft-launch, .cft-flight, .cft-gone") && getComputedStyle(document.querySelector(".scr.app")).visibility === "visible"`;
  for (const [how, opts, taken] of [["as it is", {}, false], ["in a browser with no linear()", { also: NO_LINEAR }, false], ["with the drawing taken away at the end", {}, true]]) {
    await t.test(how, async (t) => {
      const app = await opened(t, opts);
      try {
        await app.run(`__pill.showSync({ phase: "syncing", rows: 400, totalRows: 10240 })`);
        await app.until(`!!document.querySelector(".cft-launch")`, 30_000);
        await app.run(`__pill.showSync(null)`);
        await app.until(`document.documentElement.dataset.launch === "last" || ${seen}`, 10_000);
        if (taken) assert.ok(await app.run(`__takeGl()`), "it was being drawn");
        await app.until(seen, 20_000);
      } finally {
        await app.close();
      }
    });
  }
  await t.test("with less motion there is no capsule", async (t) => {
    const app = await opened(t, { less: true });
    try {
      await app.run(`__pill.showSync({ phase: "syncing", rows: 400, totalRows: 10240 })`);
      await sleep(2_500);
      assert.equal(await app.run(`!!document.querySelector(".isg") && !document.querySelector(".cft-launch") && document.documentElement.dataset.launch === undefined`), true);
      await app.run(`__pill.showSync(null)`);
      await app.until(seen, 10_000);
    } finally {
      await app.close();
    }
  });
});

test("New project is made with the capsule picked from the icons", { timeout: 120_000 }, async (t) => {
  const app = await opened(t);
  try {
    const pick = async (label) => {
      await app.run(`document.querySelector(".np-tile").click()`);
      await app.until(`!!document.querySelector('.np-ik .ikc[aria-label=${J(label)}]')`, 10_000);
      await app.run(`document.querySelector('.np-ik .ikc[aria-label=${J(label)}]').click()`);
      await app.until(`!document.querySelector(".np-ik .ikc")`, 10_000);
    };
    await app.run(`__pillNewProject.open()`);
    await app.until(`!!document.querySelector(".np-sh .cft-ring")`, 20_000);
    await pick("Anchor");
    await app.until(`!document.querySelector(".np-sh .cft-ring")`, 10_000);
    await pick("Cobalt capsule");
    await app.until(`!!document.querySelector(".np-sh .cft-ring")`, 10_000);
    // Its first frames are drawn: the ring says which is in front as it draws.
    await sleep(3_000);
    assert.equal(await app.run(`__pillNewProject.draft().capsule`), "cobalt");
  } finally {
    await app.close();
  }
});

// The screen, what its keys leave of it, and whether the sheet with its team open is longer than it: only the shortest phone's
// is. There the capsules are at their lowest already: the keys leave them taller (407), or as they were (379).
for (const [width, height, seen, longer] of [[390, 844, 443, false], [375, 667, 407, false], [360, 640, 407, true], [360, 640, 379, true]]) test(`on a phone, its keyboard up, the capsule stands whole over the name typed onto it (${width}×${height}, ${seen} left)`, { timeout: 120_000 }, async (t) => {
  const app = await opened(t, { width, height });
  try {
    await app.run(`__pillNewProject.open()`);
    await app.until(`!!document.querySelector(".np-sh .cft-ring")`, 20_000);
    await sleep(1_500);
    // Its team opened, the sheet is as long as it gets.
    await app.until(`${TEAM} && document.querySelectorAll(".np-sh .np-role .nst").length === 2`, 15_000);
    // The name takes the focus, the sheet left where Safari leaves it then: scrolled to the name, where it has somewhere to scroll.
    const left = await app.run(`(() => { const name = document.querySelector(".np-sh .np-name"), body = document.querySelector(".np-sh .u-sheet-b"); name.focus(); body.scrollTop = 120; return { named: document.activeElement === name, top: body.scrollTop }; })()`);
    assert.ok(left.named && left.top > 0 === longer, `the name has the focus, the sheet ${longer ? "scrolled to it" : "whole, nowhere to scroll"}: ${J(left)}`);
    // The keys, as iOS brings them. What they leave is the app's own to read (shell/viewport.ts), never written here: it
    // takes a keyboard it cannot see off the root the next time it measures.
    await app.run(keyboardUp(seen));
    await app.until(`(() => { const r = document.documentElement; return r.hasAttribute("data-u-kb") && r.style.getPropertyValue("--app-h") === "${seen}px" && r.style.getPropertyValue("--kb") === "${height - seen}px"; })()`, 10_000);
    await app.until(`document.querySelector(".np-sh .cft-ring").getBoundingClientRect().height < 170 && document.querySelector(".np-sh .u-sheet-b").scrollTop === 0`, 10_000);
    // Read on its way up as well as at rest: the keys' slide moves the sheet whole, and these are places within it.
    const at = await app.run(`(() => { const R = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return [r.top, r.bottom]; }; return { body: R(".np-sh .u-sheet-b"), ring: R(".np-sh .cft-ring"), name: R(".np-name"), create: R(".np-create"), agent: R(".np-agent") }; })()`);
    assert.ok(at.ring[0] >= at.body[0] - 16, `its own head room alone is above: ${J(at)}`);
    assert.ok(at.ring[1] <= at.name[0] + 1 && at.name[1] <= at.body[1] + 1, `the name whole under it: ${J(at)}`);
    assert.equal(at.create[0], at.agent[0], "the actions on one row meanwhile");
  } finally {
    await app.close();
  }
});

test("on a phone the first sync's capsule comes under its words", { timeout: 120_000 }, async (t) => {
  const app = await opened(t, { width: 390, height: 844 });
  try {
    await app.run(`__pill.showSync({ phase: "syncing", rows: 400, totalRows: 10240 })`);
    await app.until(`!!document.querySelector(".cft-launch")`, 30_000);
    await sleep(1_000);
    // It is drawn in the middle of its stage, three fifths of its height at most.
    const [words, stage] = await app.run(`[".isg .isgc", ".cft-launch"].map((s) => { const r = document.querySelector(s).getBoundingClientRect(); return [r.top, r.bottom]; })`);
    assert.ok(stage[0] + 0.2 * (stage[1] - stage[0]) >= words[1], `clear of the words: ${J({ words, stage })}`);
    assert.ok(stage[1] <= 844, "and on the screen");
    await app.run(`__pill.showSync(null)`);
    await app.until(`document.documentElement.dataset.launch === undefined && !document.querySelector(".isg, .cft-launch, .cft-flight")`, 20_000);
  } finally {
    await app.close();
  }
});

/** The iOS app as the page sees it: Capacitor's global, and a Face ID that says yes once `__owner` is set. */
const IOS = `(() => {
  const plugin = { biometricsAvailable: async () => ({ kind: "face", secure: true }), biometricsAuthenticate: async () => ({ ok: globalThis.__owner === true }), pushPermission: async () => ({ state: "prompt" }), qrScan: async () => ({ text: null }), keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }), quickAnswersTake: async () => ({ answers: [] }), getPendingShare: async () => ({ share: null }), addListener: () => ({ remove() {} }) };
  globalThis.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin };
})()`;

test("behind the App lock no outcome shipped is shown, focused or read aloud, nor said as it opens", { timeout: 240_000 }, async (t) => {
  for (const [device, width, height] of [["iPad", 834, 1194], ["phone", 390, 844]]) {
    await t.test(device, async (t) => {
      const app = await opened(t, { width, height, also: IOS });
      try {
        const project = rows(app.hub, "project")[0].id;
        const done = `(__pill.the().list({ kind: "outcome", where: { state: "done" } }) ?? null)`;
        await app.until(`${done} !== null`, 20_000);
        await sleep(500);
        /** An outcome finishes, and the page has heard: the list it hears by has it. */
        const ship = async (title) => {
          const id = madeId(cmd(app.hub, "outcome.create", { project, title }));
          assert.ok(id, `${title} made`);
          cmd(app.hub, "outcome.close", { outcome: id });
          await app.until(`${done}?.includes(${J(id)})`, 20_000);
          await sleep(300);
        };
        /** What there is of a card: its words, whether it takes the focus, and as what a reader finds its title. */
        const card = async (title) => {
          const seen = await app.run(`(() => { const top = document.querySelector(".cft-top"); const b = top.querySelector(".cft-pass > button"); b?.focus(); return { up: !!b, says: !!b?.textContent.includes(${J(title)}), focused: !!b && document.activeElement === b, inert: top.inert, hidden: top.getAttribute("aria-hidden") }; })()`);
          const { nodes } = await app.send("Accessibility.getFullAXTree");
          return { ...seen, read: nodes.some((n) => !n.ignored && n.role?.value === "button" && String(n.name?.value ?? "").includes(title)) };
        };
        const UP = { up: true, says: true, focused: true, inert: false, hidden: null, read: true };
        const NONE = { up: false, says: false, focused: false, inert: true, hidden: "true", read: false };

        // The clock a card goes home by is stopped, so it is up for as long as this takes; the next waits its turn.
        await app.run(`(globalThis.__raf = requestAnimationFrame, globalThis.requestAnimationFrame = () => 0, true)`);
        await ship("Tide tables");
        await app.until(`!!document.querySelector(".cft-pass > button")`, 10_000);
        await ship("Harbour lights");
        assert.deepEqual(await card("Tide tables"), UP, "unlocked, it is shown");

        // Put away as the lock hears it, then in front again with the owner not yet known.
        await app.run(`(() => { localStorage.setItem("pill.appLock", "1"); Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true }); document.dispatchEvent(new Event("visibilitychange")); delete document.visibilityState; return true; })()`);
        await app.until(`!!document.querySelector(".alk")`, 5_000);
        assert.deepEqual(await card("Tide tables"), NONE, "taken down as the lock engages");
        assert.equal(await app.run(`document.visibilityState`), "visible");
        await ship("Night ferry");
        assert.deepEqual(await card("Night ferry"), NONE, "shipped behind the lock");

        await app.run(`(globalThis.requestAnimationFrame = globalThis.__raf, globalThis.__owner = true, document.querySelector(".alk .alk-go").click(), true)`);
        await app.until(`!document.querySelector(".alk")`, 5_000);
        await sleep(1_500);
        assert.deepEqual(await app.run(`[...document.querySelectorAll(".cft-pass")].map((e) => e.textContent)`), [], "none of them comes as it opens");

        await app.run(`(globalThis.requestAnimationFrame = () => 0, true)`);
        await ship("Winter timetable");
        await app.until(`!!document.querySelector(".cft-pass > button")`, 10_000);
        assert.deepEqual(await card("Winter timetable"), UP, "the next to ship is shown");
      } finally {
        await app.close();
      }
    });
  }
});

// The graphics chip answers at once, but for how long the page is held up as each answer is asked for (`__busy`). Only what
// measures it asks in the turn it drew in (`drained`), and only that is held up and counted: whether the chip has caught up
// is asked later, off a timer or the next frame (`behind`), and holds up nothing.
const TIMED = `(() => {
  globalThis.requestIdleCallback = (f) => setTimeout(f, 0);
  globalThis.__asked = 0;
  const P = WebGL2RenderingContext.prototype;
  const { getSyncParameter: own, fenceSync } = P;
  const fresh = new WeakSet();
  P.fenceSync = function (...a) {
    const sync = fenceSync.apply(this, a);
    if (sync) (fresh.add(sync), queueMicrotask(() => fresh.delete(sync)));
    return sync;
  };
  P.getSyncParameter = function (sync, what) {
    if (what !== this.SYNC_STATUS) return own.call(this, sync, what);
    if (!fresh.has(sync)) return this.SIGNALED;
    const end = performance.now() + globalThis.__busy(globalThis.__asked++);
    while (performance.now() < end);
    return this.SIGNALED;
  };
})()`;
test("one busy moment turns no capsule off; a device slow every time is shown pictures", { timeout: 240_000 }, async (t) => {
  const ring = `!!document.querySelector(".np-sh .cft-ring")`;
  await t.test("one busy moment, as it is measured", async (t) => {
    const app = await opened(t, { also: `${TIMED};globalThis.__busy = (n) => (n === 1 ? 90 : 0)` });
    try {
      // One for the chip to make ready, three small, two large.
      await app.until(`globalThis.__asked >= 6`, 30_000);
      await sleep(500);
      await app.run(`__pillNewProject.open()`);
      await app.until(ring, 20_000);
    } finally {
      await app.close();
    }
  });
  await t.test("slow every time", async (t) => {
    const app = await opened(t, { also: `${TIMED};globalThis.__busy = () => 90` });
    try {
      await app.until(`globalThis.__asked >= 4`, 30_000);
      // Not on the first word of it.
      assert.equal(await app.run(`(__pillNewProject.open(), true)`), true);
      await app.until(ring, 20_000);
      await app.run(`document.querySelector(".np-sh .u-sheet-x").click()`);
      await app.until(`!document.querySelector(".np-sh")`, 10_000);
      await app.until(`globalThis.__asked >= 8`, 40_000);
      await sleep(500);
      await app.run(`__pillNewProject.open()`);
      await app.until(`!!document.querySelector(".np-tile .pic.cap")`, 20_000);
      assert.equal(await app.run(ring), false, "its icon alone");
    } finally {
      await app.close();
    }
  });
});

// Each drawing holds the page up as a software renderer does, by how much of it there is: `__heavy` ms for a million
// looks, its pixels (a band's alone) times the looks at each. At its lightest New project's ring takes about 450 ms so.
// How many whole pictures there were (one drawn in bands is one, as its last row is), and when anything was last drawn.
const MS_A_MILLION = 2_000;
const HEAVY = `(() => {
  globalThis.__heavy = ${MS_A_MILLION};
  globalThis.__draws = 0;
  globalThis.__drew = 0;
  const P = WebGL2RenderingContext.prototype;
  const { drawArrays, scissor, getUniformLocation, uniform1i } = P;
  const spps = new WeakSet();
  let band = [0, 0, 0, 0];
  let spp = 0;
  P.getUniformLocation = function (program, name) {
    const at = getUniformLocation.call(this, program, name);
    if (at && name === "uSpp") spps.add(at);
    return at;
  };
  P.uniform1i = function (at, v) {
    if (at && spps.has(at)) spp = v;
    return uniform1i.call(this, at, v);
  };
  P.scissor = function (...a) {
    band = a;
    return scissor.apply(this, a);
  };
  P.drawArrays = function (...a) {
    const end = performance.now() + (globalThis.__heavy * band[2] * band[3] * spp) / 1e6;
    drawArrays.apply(this, a);
    while (performance.now() < end);
    if (band[1] === 0) globalThis.__draws++;
    globalThis.__drew = performance.now();
  };
})()`;
const STILL = `globalThis.__draws > 0 && performance.now() - globalThis.__drew > 3_000`;
const RING = `!!document.querySelector(".np-sh .cft-ring")`;
/** Where each of these is on the page, to the pixel; null for one that is not there. */
const boxesOf = (app, all) => app.run(`${J(all)}.map((s) => { const r = document.querySelector(s)?.getBoundingClientRect(); return r ? [r.left, r.top, r.width, r.height].map(Math.round) : null; })`);
const typed = (app, field, words) => app.run(`(() => { const i = document.querySelector(${J(field)}); Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), "value").set.call(i, ${J(words)}); i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`);
/** At rest it is drawn clean, at two pixels a point: as it moves on a device too slow for it, 1.2. */
const isClean = async (app, canvas) => assert.deepEqual(await app.run(`(() => { const c = document.querySelector(${J(canvas)}); return [c.width, c.height]; })()`), await app.run(`(() => { const c = document.querySelector(${J(canvas)}); return [c.clientWidth * 2, c.clientHeight * 2]; })()`), "drawn clean");
/** New project is opened, and its ring left to come to rest. How many pictures that took. */
async function rested(app) {
  // Whatever the page drew as it came up is over, and not counted.
  await app.run(`(globalThis.__draws = 0, __pillNewProject.open(), true)`);
  await app.until(RING, 20_000);
  await app.until(STILL, 60_000);
  return app.run(`globalThis.__draws`);
}
async function shut(app) {
  await app.run(`document.querySelector(".np-sh .u-sheet-x").click()`);
  await app.until(`!document.querySelector(".np-sh")`, 10_000);
}
/** The device has been found too slow: a sheet opened now has its icon alone. */
async function foundSlow(app) {
  await app.run(`__pillNewProject.open()`);
  await app.until(`!!document.querySelector(".np-tile .pic.cap")`, 20_000);
  assert.equal(await app.run(RING), false, "its icon alone");
}

test("where each frame takes most of a second, the open sheet's ring comes to rest and stays; the next has none", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { also: HEAVY });
  try {
    const all = [".np-sh .cft-ring", ".np-name", ".np-team", ".np-create"];
    // Left alone it goes round for 14 s of its own time: 280 frames, minutes of these.
    const draws = await rested(app);
    assert.ok(draws < 40, `still after ${draws} pictures`);
    await isClean(app, ".np-sh .cft-ring");
    const before = await boxesOf(app, all);
    assert.ok(before[0]?.[3] > 0, J(before));
    // The hub's next word, as the engine tells the page of it: what the sheet shows is worked out again.
    assert.ok(await app.run(`(() => { const p = __pill.the(); for (const f of p.statusListeners) f({ ...p.status }); return p.statusListeners.size; })()`), "the page hears it");
    await sleep(1_000);
    assert.deepEqual(await boxesOf(app, all), before, "nothing moves");
    // Named, the capsule lies in front with the name on, in a picture or two and a clean one.
    await typed(app, ".np-name", "Harbour");
    await app.until(`globalThis.__draws > ${draws}`, 10_000);
    await app.until(STILL, 20_000);
    assert.ok((await app.run(`globalThis.__draws`)) <= draws + 3, "it is not played");
    await isClean(app, ".np-sh .cft-ring");
    assert.deepEqual(await boxesOf(app, all), before, "nor does anything move as it is named");
    await shut(app);
    await foundSlow(app);
  } finally {
    await app.close();
  }
});

test("as this Chrome itself draws it, the ring is soon still, and stays", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { drawn: true, also: `${HEAVY};globalThis.__heavy = 0` });
  try {
    // At 0.2 to 3 s a frame it went on for more than five minutes. On a machine that keeps up it stops by itself, after 14 s.
    await rested(app);
    assert.equal(await app.run(RING), true);
  } finally {
    await app.close();
  }
});

test("nor does a proposal card's ring go as its name is typed, once the device is found too slow", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { also: HEAVY });
  try {
    const thread = madeId(cmd(app.hub, "thread.create", { title: "A home for the launch" }));
    const ask = askOf(cmd(app.hub, "project.propose", { name: "Harbour", context: "Three threads on it and nowhere they meet." }, thread));
    await app.run(`(globalThis.__draws = 0, __pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask.id)} } }), true)`);
    const card = `.main.akv[data-ask="${ask.id}"]`;
    const name = `${card} .aki-ps-h input`;
    const all = [`${card} .aki-ps .cft-ring`, name, `${card} .aki-roles`];
    await app.until(`!!document.querySelector(${J(all[0])})`, 30_000);
    await app.until(STILL, 60_000);
    const before = await boxesOf(app, all);
    assert.ok(before.every((b) => b?.[3] > 0), J(before));
    for (const words of ["Harbour w", "Harbour wa", "Harbour wal", "Harbour wall"]) {
      await typed(app, name, words);
      await sleep(700);
      assert.deepEqual(await boxesOf(app, all), before, words);
    }
    assert.equal(await app.run(`document.querySelector(${J(name)}).value`), "Harbour wall");
    await app.until(STILL, 30_000);
    await isClean(app, all[0]);
    await foundSlow(app);
  } finally {
    await app.close();
  }
});

test("nor is a proposal card's capsule, at rest, drawn again as a comment is typed on the card", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { also: HEAVY });
  try {
    const thread = madeId(cmd(app.hub, "thread.create", { title: "A home for the launch" }));
    const ask = askOf(cmd(app.hub, "project.propose", { name: "Harbour", context: "Three threads on it and nowhere they meet." }, thread));
    await app.run(`(globalThis.__draws = 0, __pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask.id)} } }), true)`);
    const card = `.main.akv[data-ask="${ask.id}"]`;
    const ring = `${card} .aki-ps .cft-ring`;
    const note = `${card} .akb .akb-f textarea`;
    await app.until(`!!document.querySelector(${J(ring)}) && !!document.querySelector(${J(note)})`, 30_000);
    await app.until(STILL, 60_000);
    await isClean(app, ring);
    const draws = await app.run(`globalThis.__draws`);
    const words = "Call it Harbour.";
    for (let n = 1; n <= words.length; n++) {
      await typed(app, note, words.slice(0, n));
      await sleep(100);
    }
    await sleep(1_000);
    assert.equal(await app.run(`document.querySelector(${J(note)}).value`), words);
    assert.equal(await app.run(`globalThis.__draws`), draws, "not drawn for a comment");
    await isClean(app, ring);
    // Its name is what it is drawn for.
    await typed(app, `${card} .aki-ps-h input`, "Harbour w");
    await app.until(`globalThis.__draws > ${draws}`, 10_000);
    await foundSlow(app);
  } finally {
    await app.close();
  }
});

test("nor a setup discussion's capsule as its project is given another name", { timeout: 300_000 }, async (t) => {
  // As fast as it draws until the discussion is open, its capsule at its head.
  const app = await opened(t, { also: `${HEAVY};globalThis.__heavy = 0` });
  try {
    const thread = madeId(cmd(app.hub, "thread.create", { title: "A home for the launch" }));
    const ask = askOf(cmd(app.hub, "project.propose", { name: "Harbour", context: "Three threads on it and nowhere they meet." }, thread));
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
    await app.until(`!!${page(ask.id)}?.querySelector(".aki-ps .cft-ring")`, 30_000);
    await app.run(`${page(ask.id)}.querySelector(".akb .btn.pri").click()`);
    const made = await waitFor("Harbour made", () => rows(app.hub, "project").find((p) => p.name === "Harbour"));
    await app.run(`__pill.go({ project: ${J(made.id)}, screen: { kind: "thread", id: ${J(made.setup_thread)} } })`);
    const head = `.cft-setup[data-project="${made.id}"] > canvas`;
    await app.until(`!!document.querySelector(${J(head)}) && ${AT_REST}`, 30_000);
    // Over it, New project's ring is where the device is found too slow.
    await app.run(`(globalThis.__heavy = ${MS_A_MILLION}, true)`);
    await rested(app);
    await shut(app);
    const before = await boxesOf(app, [head]);
    assert.ok(before[0]?.[3] > 0, J(before));
    await app.run(`(globalThis.__draws = 0, true)`);
    cmd(app.hub, "project.rename", { project: made.id, name: "Harbour wall" });
    // It is drawn again with the new name on: the page has heard.
    await app.until(`globalThis.__draws > 0`, 20_000);
    await sleep(1_000);
    await app.until(STILL, 30_000);
    await isClean(app, head);
    assert.deepEqual(await boxesOf(app, [head]), before, "it is where it was");
    // Another word on the project, its name and icon as they were, is none of the capsule's.
    const draws = await app.run(`globalThis.__draws`);
    cmd(app.hub, "project.set_description", { project: made.id, description: "Where the launch is run from." });
    await app.until(`__pill.the().row("project", ${J(made.id)})?.description === "Where the launch is run from."`, 20_000);
    await sleep(1_000);
    assert.equal(await app.run(`globalThis.__draws`), draws, "not drawn for it");
    await foundSlow(app);
  } finally {
    await app.close();
  }
});
