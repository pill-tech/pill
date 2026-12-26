// The update controls (`update_controls_v2`) in the real app on a real hub on the Redpill track: search opens Advanced
// for the rows folded in it, Notifications' row leads to the section Pill updates itself, a schedule's From and Until
// changed one right after the other are both kept, and Advanced stands open on arrival only where something in it is set.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REDPILL: "1" });

const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const schedule = (hub) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "workspace" }), "--data", hub]).toString()).result[0].row.auto_update_schedule;
const sec = (name) => `document.querySelector(${J(`.us-page section[data-sec-name="${name}"]`)})`;
const ADVANCED = `${sec("Advanced")}?.querySelector('.upx-b')`;
const OPEN = `${ADVANCED}?.getAttribute('aria-expanded') === 'true'`;
const rowOf = (name) => `[...(${sec("Advanced")}?.querySelectorAll('.us-rows > li') ?? [])].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const goTo = async (app, area, title) => {
  await app.run(`(location.hash = '#/settings/${area}', true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(title)}`, 15_000);
};
/** The next line marked as found, kept as its mark goes on: its name, and whether it stands in the window. */
const watchFound = (app) =>
  app.run(`(() => {
    window.__found = null;
    window.__foundWatch?.disconnect();
    window.__foundWatch = new MutationObserver((ms) => {
      for (const { target: f } of ms) {
        if (window.__found || !(f instanceof Element) || !f.hasAttribute('data-found')) continue;
        const r = f.getBoundingClientRect();
        window.__found = { name: f.querySelector('.us-row-n, h2')?.textContent.trim(), tag: f.localName, page: document.querySelector('.us-page #us-t')?.textContent, shown: r.height > 0 && r.top >= 0 && r.bottom <= innerHeight };
      }
    });
    window.__foundWatch.observe(document.body, { attributes: true, attributeFilter: ['data-found'], subtree: true });
    return true;
  })()`);

test("search opens Advanced for its rows, and Notifications' row leads to Pill updates", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    for (const name of ["Auto-update schedule", "Download updates automatically"]) {
      step(`searched from General: ${name}`);
      await goTo(app, "general", "General");
      await watchFound(app);
      await app.run(`(() => { const i = document.querySelector('.us-side .u-search-in'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(name)}); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      const find = `[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === ${J(name)})`;
      await app.until(`!!${find}`);
      await app.run(`${find}.click()`);
      await app.until(`!!window.__found`, 10_000);
      assert.deepEqual(await app.run(`window.__found`), { name, tag: "li", page: "Updates", shown: true });
      assert.equal(await app.run(OPEN), true);
    }

    step("opened anew with nothing set: folded, and no search left to open it");
    await goTo(app, "general", "General");
    await goTo(app, "updates", "Updates");
    await app.until(`!!${ADVANCED}`);
    assert.equal(await app.run(OPEN), false);

    step("found where it is already on show: opened there too");
    await watchFound(app);
    await app.run(`(() => { const i = document.querySelector('.us-side .u-search-in'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'Auto-update schedule'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    const again = `[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === 'Auto-update schedule')`;
    await app.until(`!!${again}`);
    await app.run(`${again}.click()`);
    await app.until(`window.__found?.name === 'Auto-update schedule'`, 10_000);

    step("Notifications' row: its own section, brought into view");
    await watchFound(app);
    await app.run(`${sec("Version")}.querySelector('[data-detail-key="update-notifications"]').click()`);
    await app.until(`!!window.__found`, 10_000);
    assert.deepEqual(await app.run(`window.__found`), { name: "Pill updates", tag: "section", page: "Notifications", shown: true });
    assert.equal(await app.run(`location.hash`), "#/settings/notifications");
  } finally {
    await app.close();
  }
});

test("From and Until changed one right after the other are both kept; off, only what it needs is said", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const auto = (args) => cmd(app.hub, "workspace.set_auto_update", args);
    auto({ auto_update: "all", schedule: { timing: "custom", start_minute: 60, end_minute: 120 } });
    step("a schedule set: Advanced open on arrival");
    // The app has the row before the page is opened anew: that is when it is decided.
    await goTo(app, "updates", "Updates");
    await app.until(`[...(${sec("Version")}?.querySelectorAll('.us-row-v') ?? [])].some((v) => v.textContent.trim() === 'All updates')`, 10_000);
    await goTo(app, "general", "General");
    await goTo(app, "updates", "Updates");
    await app.until(`!!${rowOf("Until")}`, 10_000);
    assert.equal(await app.run(OPEN), true);

    step("both changed at once, before the hub has answered the first");
    const pick = (row, minute) => `(() => { const s = (${rowOf(row)}).querySelector('select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, '${minute}'); s.dispatchEvent(new Event('change', { bubbles: true })); })()`;
    await app.run(`(${pick("From", 1380)}, ${pick("Until", 300)}, true)`);
    const says = (row) => `(${rowOf(row)})?.querySelector('.us-row-v')?.textContent.trim()`;
    await app.until(`${says("From")} === '23:00' && ${says("Until")} === '05:00' && !${sec("Advanced")}.querySelector('[aria-busy]')`, 10_000);
    const kept = schedule(app.hub);
    assert.deepEqual([kept.timing, kept.start_minute, kept.end_minute], ["custom", 1380, 300]);

    step("set back to its defaults elsewhere: it stays as the member sees it");
    auto({ auto_update: "off" });
    await app.until(`(${rowOf("Auto-update schedule")})?.querySelector('.us-row-s')?.textContent.trim() === 'Needs Auto-update'`, 10_000);
    assert.deepEqual(await app.run(`[!!${rowOf("From")}, !!${rowOf("Until")}, (${rowOf("Auto-update schedule")}).querySelector('select').disabled]`), [false, false, true]);
    auto({ schedule: { timing: "immediately" } });
    await app.until(`${says("Auto-update schedule")} === 'Immediately'`, 10_000);
    assert.equal(await app.run(OPEN), true, "never folded by itself");

    step("folded by the member: a schedule set elsewhere does not open it");
    await app.run(`${ADVANCED}.click()`);
    auto({ auto_update: "all", schedule: { timing: "night" } });
    await app.until(`[...${sec("Version")}.querySelectorAll('.us-row-v')].some((v) => v.textContent.trim() === 'All updates')`, 10_000);
    assert.equal(await app.run(OPEN), false);
  } finally {
    await app.close();
  }
});
