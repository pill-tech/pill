// The test browser's screen scale (browser.mjs DSF, or `openApp({ scale })`): said at launch, never as a CDP scale, so
// a sandboxed View drawn in a process of its own (an out-of-process frame under site-per-process) lays out at its own
// width. Chrome applies a `setDeviceMetricsOverride` scale to such a frame as a zoom of launch / override: its page
// read `innerWidth` 512 in a 1024px frame at a CDP 2x, 680 in a 340px one at a CDP 1x over a 2x launch.
// Checked on a real View (an ask's `html_view` block) at a desktop and a phone width on a 2x screen and a phone on a
// 1x one, before and after a test sends a `deviceScaleFactor` of 2, 1 and 3; and the window's pictures at the launch's.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { DSF, PHONE_MAX, asSent, dsfFlags, dsfMismatch, dsfStrict, openApp, scaleOf } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** The hub's own command; what it said when it refused, as the error. */
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    throw new Error(`${name}: ${String(e.stdout ?? "").slice(0, 1500) || e.message}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A PNG's width and height, from its header. */
const pngSize = (b64) => {
  const b = Buffer.from(b64, "base64");
  return { w: b.readUInt32BE(16), h: b.readUInt32BE(20) };
};

/** The View's frame as the app lays it out, and its page as it lays itself out, in the frame's own process. */
async function measure(app, frame) {
  // The frame's own layout width (offsetWidth): a desktop View in a narrower card is a 1024px frame drawn scaled down
  // (a transform), which its box on screen shows and its page never sees.
  const host = await app.run(`(() => { const f = ${frame}; return { w: f.offsetWidth, shown: f.getBoundingClientRect().width, src: f.src }; })()`);
  let target;
  let seen = [];
  for (let tries = 0; tries < 200 && !target; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    const views = targetInfos.filter((t) => t.type === "iframe" && t.url.includes("/sandbox/frame"));
    seen = targetInfos.map((t) => `${t.type} ${t.url}`);
    target = views.find((t) => t.url === host.src) ?? (views.length === 1 ? views[0] : undefined);
    if (!target) await sleep(50);
  }
  assert.ok(target, `the View is a frame in a process of its own (a target apart): ${J(seen)}`);
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  try {
    const r = await app.cdp("Runtime.evaluate", { expression: "({ inner: innerWidth, dpr: devicePixelRatio, doc: document.documentElement.clientWidth })", returnByValue: true }, sessionId);
    return { frame: host.w, shown: Math.round(host.shown * 100) / 100, ...r.result.value };
  } finally {
    await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
  }
}

test("a launch scale that is not a positive number is the default; every CDP scale is left to the launch", () => {
  for (const bad of [0, -1, null, undefined, NaN, Infinity, "2"]) assert.equal(scaleOf(bad), DSF, `scaleOf(${String(bad)})`);
  for (const good of [1, 1.5, 2, 3]) assert.equal(scaleOf(good), good);
  assert.deepEqual(dsfFlags(0), [`--force-device-scale-factor=${DSF}`]);
  assert.deepEqual(dsfFlags(1), ["--force-device-scale-factor=1"]);
  for (const asked of [1, 2, 3]) assert.equal(asSent("Emulation.setDeviceMetricsOverride", { width: 9, height: 9, deviceScaleFactor: asked, mobile: false }).deviceScaleFactor, 0);
  const other = { deviceScaleFactor: 2 };
  assert.equal(asSent("Page.captureScreenshot", other), other, "other calls as sent");
});

test("a key pressed with Ctrl or Meta is left to the page, never to the browser's own shortcut; any other key goes as sent", () => {
  const press = (modifiers, type = "rawKeyDown") => ({ type, key: "n", code: "KeyN", windowsVirtualKeyCode: 78, nativeVirtualKeyCode: 78, modifiers });
  // Ctrl, Meta, and each with Alt or Shift.
  for (const held of [2, 4, 6, 3, 5, 10, 12]) {
    for (const type of ["rawKeyDown", "keyDown", "keyUp"]) {
      const asked = press(held, type);
      assert.deepEqual(asSent("Input.dispatchKeyEvent", asked), { type, key: "n", code: "KeyN", windowsVirtualKeyCode: 78, modifiers: held }, `${type}, modifiers ${held}`);
      assert.equal(asked.nativeVirtualKeyCode, 78, "the caller's own params are left alone");
    }
  }
  // None, Alt, Shift, both, and a key that says nothing of any.
  for (const held of [0, 1, 8, 9, undefined]) {
    const asked = press(held);
    assert.equal(asSent("Input.dispatchKeyEvent", asked), asked, `modifiers ${held}`);
  }
  const plain = { type: "keyDown", key: "n", modifiers: 2 };
  assert.equal(asSent("Input.dispatchKeyEvent", plain), plain, "no native code to leave out");
});

test("a CDP scale that is neither 0 nor the launch's is a mismatch; PILL_DSF_STRICT=1 alone makes it strict", () => {
  const set = (d) => ({ width: 9, height: 9, deviceScaleFactor: d, mobile: false });
  for (const [asked, scale] of [[0, 2], [0, 1], [2, 2], [1, 1], [undefined, 2]]) {
    assert.equal(dsfMismatch("Emulation.setDeviceMetricsOverride", set(asked), scale), null, `${asked} over a ${scale}x launch`);
  }
  for (const [asked, scale] of [[1, 2], [2, 1], [3, 2]]) {
    assert.match(dsfMismatch("Emulation.setDeviceMetricsOverride", set(asked), scale), new RegExp(`^browser\\.mjs: deviceScaleFactor ${asked} over CDP is ignored; this browser draws at its launch scale ${scale} `));
  }
  assert.equal(dsfMismatch("Page.captureScreenshot", { deviceScaleFactor: 3 }, 2), null, "only setDeviceMetricsOverride");
  const was = process.env.PILL_DSF_STRICT;
  try {
    for (const [v, on] of [[undefined, false], ["", false], ["0", false], ["true", false], ["1", true]]) {
      if (v === undefined) delete process.env.PILL_DSF_STRICT;
      else process.env.PILL_DSF_STRICT = v;
      assert.equal(dsfStrict(), on, `PILL_DSF_STRICT=${String(v)}`);
    }
  } finally {
    if (was === undefined) delete process.env.PILL_DSF_STRICT;
    else process.env.PILL_DSF_STRICT = was;
  }
});

test("strict: a CDP scale other than the launch's throws at the call; 0 and the launch's pass", async (t) => {
  const app = await openApp({ width: 390, height: 844, bare: true, strict: true, signal: t.signal });
  try {
    const at = { width: 390, height: 844, mobile: true };
    await app.send("Emulation.setDeviceMetricsOverride", { ...at, deviceScaleFactor: 0 });
    await app.send("Emulation.setDeviceMetricsOverride", { ...at, deviceScaleFactor: DSF });
    // Thrown before it is sent, not a rejection: a `.catch(() => {})` on the call cannot swallow it.
    assert.throws(() => app.send("Emulation.setDeviceMetricsOverride", { ...at, deviceScaleFactor: 1 }).catch(() => {}), /deviceScaleFactor 1 over CDP is ignored; this browser draws at its launch scale 2 .*\[PILL_DSF_STRICT\]/);
    assert.throws(() => app.cdp("Emulation.setDeviceMetricsOverride", { ...at, deviceScaleFactor: 3 }), /\[PILL_DSF_STRICT\]/, "app.cdp too");
    // Nothing was sent (both throws above are synchronous): the page is still the launch's, laid out as asked.
    assert.deepEqual(await app.run(`({ w: innerWidth, dpr: devicePixelRatio })`), { w: 390, dpr: DSF });
  } finally {
    await app.close();
  }
  const one = await openApp({ width: 390, height: 844, bare: true, scale: 1, strict: true, signal: t.signal });
  try {
    await one.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    assert.throws(() => one.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true }), /launch scale 1 /);
  } finally {
    await one.close();
  }
});

for (const [width, height, scale] of [
  [1440, 900, DSF],
  [390, 844, DSF],
  [390, 844, 1],
]) {
  test(`a sandboxed View at ${width} lays out at its own width on the ${scale}x screen`, async (t) => {
    // Not strict whatever PILL_DSF_STRICT says: it sends 1x and 3x on purpose, to see them said once and left alone.
    const app = await openApp({ width, height, scale, strict: false, signal: t.signal });
    try {
      const top = await app.run(`({ w: innerWidth, h: innerHeight, dpr: devicePixelRatio })`);
      assert.deepEqual(top, { w: width, h: height, dpr: scale }, `the window as opened, on a ${scale}x screen`);
      const shot = pngSize((await app.send("Page.captureScreenshot", { format: "png" })).data);
      assert.deepEqual(shot, { w: width * scale, h: height * scale }, `the window's picture at ${scale}x`);

      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      assert.ok(routine, "the seed has a routine");
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `View width ${width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");
      const TITLE = `Check the view ${width}`;
      const raised = cmd(app.hub, "ask.raise", {
        thread: ran,
        title: TITLE,
        context: "A small page to look at.",
        blocks: [{ kind: "html_view", title: "Wide", html: "<div style='width:100%;height:40px;background:#888'></div><p>One line of words.</p>", height: 240 }],
        parts: [{ kind: "choice", question: "Good?", options: [{ id: "yes", label: "Yes", consequence: "It ships." }, { id: "no", label: "No", consequence: "Nothing moves." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
      assert.ok(ask, J(raised).slice(0, 800));

      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ran)} } })`);
      const card = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(TITLE)})`;
      await app.until(`(() => { const c = ${card}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.rbk-sum'); })()`, 20_000);
      await app.run(`${card}.querySelector('.rbk-sum').click()`);
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      const frame = `${pane}?.querySelector('.rbk-html .vhv iframe')`;
      await app.until(`(() => { const f = ${frame}; return !!f && f.getBoundingClientRect().width > 0; })()`, 20_000);
      await sleep(300);

      const first = await measure(app, frame);
      console.log(`oopif ${width}@${scale}x: ${J(first)}`);
      assert.equal(first.dpr, scale, `the View is on the ${scale}x screen: ${J(first)}`);
      assert.ok(Math.abs(first.inner - first.frame) <= 1, `the View lays out ${first.inner}px across a ${first.frame}px frame (zoomed by a CDP scale?)`);
      assert.ok(Math.abs(first.doc - first.inner) <= 20, `its page is as wide as its window: ${J(first)}`);

      // As tests still send it: the launch scale, a 1x and a 3x over CDP, each left to the launch (browser.mjs asSent).
      // Said once on stderr, for the first scale that is not the launch's (browser.mjs), however many follow.
      const said = [];
      const write = process.stderr.write;
      process.stderr.write = function (chunk, ...rest) {
        if (String(chunk).startsWith("browser.mjs: deviceScaleFactor")) said.push(String(chunk));
        return write.call(this, chunk, ...rest);
      };
      try {
        for (const asked of [2, 1, 3]) {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: asked, mobile: width <= PHONE_MAX });
          // Polled for 2 s: a slow box may lay the frame out again late, and one early read would pass on the old layout.
          let again;
          for (const end = Date.now() + 2_000; ; await sleep(150)) {
            again = await measure(app, frame);
            if (Math.abs(again.inner - again.frame) > 1 || again.dpr !== scale || Date.now() > end) break;
          }
          console.log(`oopif ${width}@${scale}x after deviceScaleFactor ${asked}: ${J(again)}`);
          assert.equal(again.dpr, scale, `still on the ${scale}x screen after deviceScaleFactor ${asked}: ${J(again)}`);
          assert.ok(Math.abs(again.inner - again.frame) <= 1, `after a test's deviceScaleFactor ${asked} the View lays out ${again.inner}px across a ${again.frame}px frame`);
          const after = pngSize((await app.send("Page.captureScreenshot", { format: "png" })).data);
          assert.deepEqual(after, { w: width * scale, h: height * scale }, `the window's picture still at ${scale}x after deviceScaleFactor ${asked}`);
        }
      } finally {
        process.stderr.write = write;
      }
      assert.equal(said.length, 1, `one warning for the scales over CDP that are not the launch's: ${J(said)}`);
      assert.match(said[0], new RegExp(`deviceScaleFactor ${scale === 1 ? 2 : 1} over CDP is ignored; this browser draws at its launch scale ${scale}`));
    } finally {
      await app.close();
    }
  });
}
