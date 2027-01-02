// "Keep waiting" turns a sign-in's help back to its wait, and "Stop waiting" comes in the foot in its stead: how far the
// two stand on each other, by screen, and that a double press on the first never ends the sign-in by the second, nor one
// outside the sheet, whose first half turns the help back too, by closing it. On a real hub, the device's own bridge stood
// in for (oauth-capture-device.mjs), with an iPad's and an iPhone's user agent too.
//
//   CHROME=… node --test test/integrations-keep-waiting-e2e.test.mjs   (release pill-hub, pill-node, stand-in node)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { missing, withHubEnv } from "./integrations-live-node.mjs";
import { button, pressOutside, pressThenNext, sleep, words } from "./integrations-setup-wait-lib.mjs";
import { DEVICE } from "./oauth-capture-device.mjs";

const why = missing();
const J = JSON.stringify;
const safari = (device) => `Mozilla/5.0 (${device} like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1`;
const VIEWS = [
  ["desktop", 1440, 900, ""],
  ["tablet", 834, 1194, safari("iPad; CPU OS 19_0")],
  ["phone", 390, 844, safari("iPhone; CPU iPhone OS 19_0")],
];
const KEEP = /^Keep waiting$/;
const STOP = /^Stop waiting$/;
const LISTENS = "__oac.open().filter((c) => c.state === 'shots').length";

/** The box of the foot's button whose words are `says`, in whole pixels; null where there is none. */
const box = (app, says) =>
  app.run(`(() => {
    const b = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].find((b) => b.getClientRects().length && b.textContent.trim() === ${J(says)});
    if (!b) return null;
    const r = b.getBoundingClientRect();
    return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) };
  })()`);
/** How much of `a`, in %, lies under `b`. */
const shared = (a, b) => {
  const over = (at, size) => Math.max(0, Math.min(a[at] + a[size], b[at] + b[size]) - Math.max(a[at], b[at]));
  return Math.round((100 * over("x", "w") * over("y", "h")) / (a.w * a.h));
};
/** Pressed anywhere in the sheet, by its words. */
const press = async (app, says) => {
  await app.until(
    `(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => b.getClientRects().length && !b.disabled && b.textContent.trim() === ${J(says)}); b?.click(); return !!b; })()`,
    15_000,
  );
};

/** PagerDuty's sign-in begun and waited on, a minute gone by. */
async function waiting(app) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && !!document.querySelector('.col, .main')`, 40_000);
  await app.run(`(location.hash = '#/settings/integrations/pagerduty', true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await app.run(`(__pill.integrations.openSetup({ integration: "pagerduty" }), true)`);
  await app.until(`!!document.querySelector('.u-sheet input')`, 15_000);
  await sleep(400);
  for (const [found, text] of [
    ["[...document.querySelectorAll('.u-sheet label')].filter((l) => l.textContent.trim().startsWith('Client ID')).map((l) => l.control ?? l.parentElement.querySelector('input'))[0]", "client-1"],
    ["document.querySelector('.u-sheet [data-k=client_secret] :is(.um-secret-in, input, textarea)')", "secret-1"],
  ]) {
    assert.ok(await app.run(`(() => { const i = ${found}; i?.scrollIntoView({ block: 'center' }); i?.focus(); return !!i; })()`), `a field for ${text}`);
    await app.send("Input.insertText", { text });
    await sleep(150);
  }
  await press(app, "Connect PagerDuty");
  await app.until(`${LISTENS} === 1`, 15_000);
  await app.run("(__oac.late(), true)");
}
/** The help opened, and settled. */
async function help(app) {
  await press(app, "Not working?");
  await app.until(`!!document.querySelector('.u-sheet .um-int-steps input[placeholder^="Starts with"]')`, 10_000);
  await sleep(700);
}

/** The app on a screen of `VIEWS`, PagerDuty's sign-in waited on. */
async function opened(t, [, width, height, ua]) {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "oauth_loopback_capture" }, () => openApp({ width, height, hover: !ua, plugins: true, signal: t.signal }));
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: DEVICE });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: !!ua });
    if (ua) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setUserAgentOverride", { userAgent: ua });
    }
    await waiting(app);
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

for (const at of VIEWS) {
  const [view, width, height] = at;
  test(`a double press on Keep waiting leaves the sign-in going: ${view}, ${width}x${height}`, { skip: why || false, timeout: 180_000 }, async (t) => {
    const app = await opened(t, at);
    try {
      // The same spot again, whatever stands there by then; then "Stop waiting" itself, wherever it stands.
      for (const there of [false, true]) {
        let done = false;
        for (let n = 0; n < 6 && !done; n++) {
          await help(app);
          const keep = await box(app, "Keep waiting");
          const { on, made } = await pressThenNext(app, KEEP, STOP, there);
          t.diagnostic(`${view}: the second press on "${on}", ${made}ms after the first`);
          // A busy machine's slower try says nothing: where it ended the sign-in, it is begun again.
          if (made >= 500) {
            await sleep(300);
            if (!(await app.run(LISTENS))) await waiting(app);
            continue;
          }
          done = true;
          if (there) assert.match(on, STOP, "pressed itself");
          await sleep(600);
          assert.equal(await app.run(LISTENS), 1, `the sign-in is still listened for, the second press on "${on}": ${await words(app)}`);
          const stop = await box(app, "Stop waiting");
          assert.ok(stop, `and it still waits: ${await words(app)}`);
          if (!there) t.diagnostic(`${view}: Keep waiting ${J(keep)}, Stop waiting ${J(stop)}: ${shared(keep, stop)}% of the first is under the second`);
        }
        assert.ok(done, "this machine never pressed twice within 500ms");
      }

      // A press of its own ends it.
      assert.ok(await button(app, STOP));
      const stop = await box(app, "Stop waiting");
      await press(app, "Stop waiting");
      await app.until(`__oac.open().length === 0`, 5000);
      await sleep(600);
      const after = await box(app, "Connect PagerDuty");
      t.diagnostic(`${view}: after Stop waiting, Connect PagerDuty ${J(after)}: ${after ? shared(stop, after) : 0}% of it is where Stop waiting was`);
    } finally {
      await app.close();
    }
  });

  test(`a double press outside turns the help back and leaves the sign-in going: ${view}, ${width}x${height}`, { skip: why || false, timeout: 180_000 }, async (t) => {
    const app = await opened(t, at);
    try {
      let done = false;
      for (let n = 0; n < 6 && !done; n++) {
        await help(app);
        const { on, made } = await pressOutside(app, STOP);
        t.diagnostic(`${view}: the second press on "${on}", ${made}ms after the first`);
        await sleep(600);
        // As over: a busy machine's slower try says nothing, and is made again.
        if (made >= 500) {
          if (!(await app.run(LISTENS))) await waiting(app);
          continue;
        }
        done = true;
        assert.equal(on, "outside", "the same spot, outside still");
        assert.equal(await app.run(LISTENS), 1, `the sign-in is still listened for: ${await words(app)}`);
        assert.ok(await button(app, STOP), `and the sheet still waits: ${await words(app)}`);
      }
      assert.ok(done, "this machine never pressed twice within 500ms");

      // A press of its own there closes the sheet, and the sign-in with it.
      await pressOutside(app);
      await app.until(`!document.querySelector('.u-sheet') && __oac.open().length === 0`, 5000);
    } finally {
      await app.close();
    }
  });
}
