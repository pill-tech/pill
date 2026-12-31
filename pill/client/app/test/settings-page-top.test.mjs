// A page of Settings opened from far down another starts at its own top, and Back returns to where the member was
// (itm_01MAESRC2W0KKSCG05QFDC3GS5): every page of Settings is drawn in the one pane, so a device's page opened by
// its address from the foot of Notifications stood as far down, its name, presets and first choices off the screen, and
// Back put the row pressed in the middle of the screen (or left the page at its top) rather than where it was. On the
// phone 390x844 and the iPad on its side 1194x834 with a finger, and the desktop 1440x900 with a mouse.
//
// CHROME=… node --test test/settings-page-top.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
/** How far down the page is: it scrolls in the pane around it (`.main`), or in its own body. */
const top = `(() => { const b = document.querySelector('.us-page > .u-body'); return Math.round(Math.max(b.scrollTop, b.closest('.main')?.scrollTop ?? 0)); })()`;
/** The last row that opens this device's page: its own under Devices, not the shortcut at the top. */
const row = `[...document.querySelectorAll('.us-page [data-detail-key^="notify-device:"]')].at(-1)`;
/** Where that row stands on the screen. */
const y = `Math.round(${row}.getBoundingClientRect().top)`;

for (const v of [
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "tablet", width: 1194, height: 834, finger: true },
  { name: "desktop", width: 1440, height: 900, finger: false },
]) {
  test(`${v.name} ${v.width}x${v.height}: a device's page opens at its top; Back is where the member was`, { timeout: 120_000 }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, scale: 1, signal: t.signal });
    try {
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      if (v.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?top=1#/settings/notifications` });
      await app.until(`typeof __pill !== 'undefined' && ${title} === 'Notifications' && !!${row}`, 30_000);
      const down = async () => {
        await app.until(`(${row}.scrollIntoView({ block: 'end', behavior: 'instant' }), ${top} > 100)`, 15_000);
        await new Promise((r) => setTimeout(r, 300));
        await app.run(`(${row}.scrollIntoView({ block: 'end', behavior: 'instant' }), true)`);
      };
      const opened = async (how) => {
        await app.until(`!!${title} && ${title} !== 'Notifications' && !!document.querySelector('.nt-presets')`, 15_000);
        await new Promise((r) => setTimeout(r, 500));
        assert.equal(await app.run(top), 0, `${how}: its top, never as far down as the row was`);
      };
      // Pressed, then Back: the row stands where it was pressed, whatever has come above it since.
      await down();
      const from = await app.run(y);
      await app.run(`(${row}.click(), true)`);
      await opened("pressed");
      await app.run(`history.back()`);
      await app.until(`${title} === 'Notifications' && !!${row}`, 15_000);
      await new Promise((r) => setTimeout(r, 800));
      const back = await app.run(y);
      assert.ok(Math.abs(back - from) <= 2, `Back: the row at ${from}, not ${back}`);
      // Opened by its address (a link, a search of Settings).
      await down();
      await app.run(`(location.hash = '#/settings/notifications/devices/' + ${row}.dataset.detailKey.slice('notify-device:'.length), true)`);
      await opened("by its address");
    } finally {
      await app.close();
    }
  });
}
