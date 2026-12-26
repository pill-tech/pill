// A built-in View's newer version, in Chrome in the real app on a real hub: a copy of the Delivery Matrix an earlier
// release made says it has an update (All views, its own bar, a phone's menu) and takes it in place, an edited copy beside it
// says nothing and keeps its edit, and a hub that does not offer the part (`feat:stock_view_updates`) shows and is asked
// nothing.
//
//   CHROME=… [SHOTS=<folder>] node --test test/stock-view-updates-browser.test.mjs
//
// Only the hub makes a built-in View, and nothing in the app installs one yet: the older copies are published as a
// member's, then given their lineage in the record's own file before the hub starts again. With SHOTS, each surface is
// also kept as a picture on a desktop, a tablet and a phone, Dark and Light. Skipped with no built hub or no browser.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { packages } from "./stock-views-shots.mjs";
import { cmd, HUB, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const skip = !(existsSync(HUB) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;
const OFFERED = { PILL_HUB_FEATURES: "stock_view_updates,view_data_contracts" };
const NOT_OFFERED = { PILL_HUB_FEATURES: "-stock_view_updates,view_data_contracts" };
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
// Narrower phones, for All views' rows alone.
const NARROWER = [375, 360];
const DAY = 86_400_000;

test("in Chrome: an unedited built-in View is offered its newer version and takes it; an edited one is left alone", { skip, timeout: 900_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { DatabaseSync } = await import("node:sqlite");
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(OFFERED);
  const app = await openApp({ width: 1440, height: 900, realistic: true, restartable: true, signal: t.signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  await app.listen();
  try {
    const project = rows(app.hub, "project").find((p) => p.name === "Cobalt").id;
    const { manifest: m, html } = packages().find((p) => p.manifest.template_id === "video_production.delivery_matrix");
    const older = `${html}\n<!-- as an earlier release shipped it -->`;
    const view = (slug) => rows(app.hub, "sidebar_page").find((v) => v.project === project && v.slug === slug);
    for (const slug of ["delivery", "delivery-ours"]) cmd(app.hub, "sidebar_page.upsert", { project, slug, title: "Older", icon: m.icon, layout: m.layout, html: older, contracts: m.contracts });
    const db = new DatabaseSync(join(app.hub, "record.db"));
    db.exec("PRAGMA busy_timeout = 10000");
    for (const slug of ["delivery", "delivery-ours"]) {
      const { id } = view(slug);
      const row = JSON.parse(db.prepare("SELECT body FROM r_sidebar_page WHERE id = ?").get(id).body);
      row.origin = { template_id: m.template_id, template_version: "1.0.0", base_sha256: row.bundle_sha256, state: "built_in" };
      for (const v of row.versions) v.origin_state = "built_in";
      db.prepare("UPDATE r_sidebar_page SET body = ? WHERE id = ?").run(J(row), id);
    }
    db.close();

    const settled = () => app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 60_000);
    const restart = async (env) => {
      await app.restartHub("9.9.9", env);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await settled();
    };
    await restart(OFFERED);
    // Named again, so their rows reach the page; then one is edited, as a member's agent would.
    cmd(app.hub, "sidebar_page.update_meta", { page: view("delivery").id, title: m.title });
    cmd(app.hub, "sidebar_page.update_meta", { page: view("delivery-ours").id, title: "Our deliveries" });
    cmd(app.hub, "sidebar_page.upsert", { page: view("delivery-ours").id, html: `${html}\n<!-- ours -->`, contracts: m.contracts });
    assert.deepEqual([view("delivery").origin.state, view("delivery-ours").origin.state], ["built_in", "forked"]);
    // Last changed days ago, as a View with an update waiting mostly is: written in the record's own file, then read
    // by the hub and the page from nothing.
    const aged = new DatabaseSync(join(app.hub, "record.db"));
    aged.exec("PRAGMA busy_timeout = 10000");
    for (const [slug, days] of [["delivery", 12], ["delivery-ours", 3]]) aged.prepare("UPDATE r_sidebar_page SET body = json_set(body, '$.updated_at', ?) WHERE id = ?").run(BigInt(Date.now() - days * DAY), view(slug).id);
    aged.close();
    const [url, origin] = await app.run("[location.href, location.origin]");
    await app.send("Page.navigate", { url: "about:blank" });
    await app.until(`location.href === "about:blank"`, 10_000);
    await app.send("Storage.clearDataForOrigin", { origin, storageTypes: "indexeddb" });
    await app.restartHub("9.9.9", OFFERED);
    await app.send("Page.navigate", { url });
    await settled();

    const go = async (screen) => {
      await app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
      if (screen.kind === "view") await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
      await sleep(900);
    };
    const dress = async (device, mode) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await settled();
    };
    const shot = async (what, device, mode) => { if (SHOTS) await app.shot(join(SHOTS, `update-${what}-${device.name}-${mode}.png`)); };
    /** All views' rows: each one's name and whether it says it has an update; whether anything goes sideways; and the
     *  badge itself: a capsule clear of the words before it and the ⋯ after, its row's facts on one line and the row no
     *  taller than another. */
    const INDEX = `({ said: [...document.querySelectorAll(".vw-irow")].filter((r) => r.querySelector(".vw-up")).map((r) => r.querySelector(".vw-ln").textContent), names: [...document.querySelectorAll(".vw-irow .vw-ln")].map((e) => e.textContent), over: document.documentElement.scrollWidth - innerWidth, badge: (() => { const b = document.querySelector(".vw-irow .vw-up"); if (!b) return null; const row = b.closest(".vw-irow"), r = b.getBoundingClientRect(), words = [...row.querySelectorAll(".vw-ln, .vw-ls > *")].map((e) => { const n = document.createRange(); n.selectNodeContents(e); return n.getBoundingClientRect().right; }); return { word: b.textContent, facts: row.querySelector(".vw-ls").innerText.split(/\\s*\\n\\s*/).join(" "), lines: new Set([...row.querySelectorAll(".vw-ls > *")].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().top))).size, tall: Math.round(row.getBoundingClientRect().height), round: parseFloat(getComputedStyle(b).borderRadius) >= r.height / 2, before: Math.round(r.left - Math.max(...words)), after: Math.round(row.querySelector(".vw-le").getBoundingClientRect().left - r.right), rows: new Set([...document.querySelectorAll(".vw-irow")].map((e) => Math.round(e.querySelector(".vw-open").getBoundingClientRect().height))).size }; })() })`;
    const BUTTON = `[...document.querySelectorAll(".vw-screen .u-bar .u-btn")].filter((b) => b.textContent.trim() === "Update")`;
    const bar = () => app.run(`(() => { const [b, ...more] = ${BUTTON}; const r = b?.getBoundingClientRect(); return { n: b ? 1 + more.length : 0, tip: b?.title ?? null, tall: r ? r.height : 0, top: r ? r.top : 0, title: (document.querySelector(".vw-screen .u-bar h1, .vw-screen h1")?.scrollWidth ?? 0) - (document.querySelector(".vw-screen .u-bar h1, .vw-screen h1")?.clientWidth ?? 0), over: document.documentElement.scrollWidth - innerWidth }; })()`);
    const menu = async () => {
      await app.run(`(document.querySelector('.vw-screen [aria-label="View actions"]').click(), true)`);
      await app.until(`document.querySelectorAll('[role="menuitem"]').length > 3`, 10_000);
      await sleep(300);
      return app.run(`[...document.querySelectorAll('[role="menuitem"]')].map((e) => e.textContent.trim())`);
    };
    const shut = async () => { await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }); await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }); await sleep(300); };

    for (const device of DEVICES) {
      for (const mode of SHOTS ? ["dark", "light"] : ["dark"]) {
        await dress(device, mode);
        await go({ kind: "views" });
        for (const at of device.mobile ? [device, ...NARROWER.map((width) => ({ ...device, name: `phone-${width}`, width }))] : [device]) {
          if (at !== device) {
            await app.send("Emulation.setDeviceMetricsOverride", { width: at.width, height: at.height, deviceScaleFactor: 0, mobile: true });
            await app.until(`innerWidth === ${at.width}`, 10_000);
            await sleep(300);
          }
          const index = await app.run(INDEX);
          console.log(`MEASURE index ${at.name} ${mode} ${J(index)}`);
          assert.deepEqual(index.said, [m.title], `${at.name}: the unedited one alone`);
          assert.ok(index.names.includes("Our deliveries") && index.over <= 0, J(index));
          assert.equal(index.badge.word, device.mobile ? "Update" : "Update available", at.name);
          assert.ok(index.badge.facts.includes("Updated 12 days ago") && index.badge.lines === 1, `${at.name}: ${J(index.badge)}`);
          assert.ok(index.badge.round && index.badge.before >= 8 && index.badge.after >= 0 && index.badge.rows === 1, `${at.name}: ${J(index.badge)}`);
          await shot("index", at, mode);
        }
        if (device.mobile) await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: true });
        await go({ kind: "view", slug: "delivery" });
        const b = await bar();
        console.log(`MEASURE bar ${device.name} ${mode} ${J(b)}`);
        assert.equal(b.n, device.mobile ? 0 : 1, `${device.name}: Update in the bar, but on a phone`);
        assert.equal(b.tip, device.mobile ? null : `Update to ${m.template_version}`, `${device.name}: to which version`);
        assert.ok(b.over <= 0 && (device.mobile || (b.tall >= (device.touch ? 44 : 24) && b.top >= 0)), J(b));
        await shot("view", device, mode);
        // Said once: first in a phone's menu, whose bar has no room; elsewhere the bar has it, and every row, Delete the
        // last, is in sight.
        const lines = await menu();
        assert.deepEqual(lines.filter((l) => l.startsWith("Update")), device.mobile ? [`Update to ${m.template_version}`] : [], `${device.name}: in the bar or the menu, never both`);
        if (device.mobile) assert.ok(lines[0].startsWith("Update"), `${device.name}: first in the menu`);
        const fold = await app.run(`(() => { const m = document.querySelector('[role="menu"]'); return m.scrollHeight - m.clientHeight; })()`);
        console.log(`MEASURE menu ${device.name} ${mode} ${J({ rows: lines.length, fold })}`);
        assert.ok(fold <= 1, `${device.name}: ${fold}px of the menu under its fold`);
        await shot("menu", device, mode);
        await shut();
        await go({ kind: "view", slug: "delivery-ours" });
        assert.equal((await bar()).n, 0, `${device.name}: nothing for the edited one`);
      }
    }

    // A hub that does not offer the part, the older copy still there: nothing drawn, nothing asked.
    await restart(NOT_OFFERED);
    await app.run(`(() => { const p = __pill.the(), read = p.read; window.__asked = []; p.read = (name, ...rest) => { window.__asked.push(name); return read.call(p, name, ...rest); }; return true; })()`);
    await go({ kind: "views" });
    assert.deepEqual((await app.run(INDEX)).said, []);
    await go({ kind: "view", slug: "delivery" });
    assert.equal((await bar()).n, 0);
    assert.ok(!(await menu()).some((l) => l.startsWith("Update")));
    await shut();
    assert.deepEqual(await app.run(`window.__asked.filter((n) => n.startsWith("view_offer."))`), []);
    await restart(OFFERED);

    await dress(DEVICES[0], "dark");
    await go({ kind: "view", slug: "delivery" });
    // The line dropped as it was asked: said as a fault, never as done nor as failed, and Update is still there.
    const TOAST = `(() => { const c = document.querySelector(".u-toasts .u-toast-item:not([data-leaving]) .u-toast-card"); return c && { tone: c.dataset.tone ?? null, text: c.textContent.trim() }; })()`;
    await app.run(`(() => { const p = __pill.the(), read = p.read; p.read = (name, ...rest) => { if (name !== "view_offer.update") return read.call(p, name, ...rest); p.read = read; return Promise.reject(new Error("the line dropped")); }; return true; })()`);
    await app.run(`(${BUTTON}[0].click(), true)`);
    await app.until(`!!${TOAST}`, 10_000);
    const cut = await app.run(TOAST);
    console.log(`MEASURE cut-off toast ${J(cut)}`);
    assert.equal(cut.tone, "fault");
    assert.ok(cut.text.includes("Connection lost. The update may not have finished."), J(cut));
    await sleep(500);
    await shot("cut-off", DEVICES[0], "dark");
    assert.equal((await bar()).n, 1);
    await app.until(`!document.querySelector(".u-toasts .u-toast-item")`, 30_000);

    // Taken: the hub's own version of it in place, said, and nothing more to offer.
    // Read now: opening the edited one above said it ready, which its row keeps.
    const [before, fork] = [view("delivery"), view("delivery-ours")];
    await app.run(`(${BUTTON}[0].click(), true)`);
    await app.until(`document.body.innerText.includes(${J(`Updated to ${m.template_version}`)})`, 20_000);
    await app.until(`${BUTTON}.length === 0 && !!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
    // The new version itself drawn, not the one before it still on screen: the app tells the hub as it says it is ready.
    for (let i = 0; view("delivery").last_good_version !== before.version + 1; i++) {
      assert.ok(i < 60, "the new version never said it was ready");
      await sleep(500);
    }
    await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe') && !document.querySelector(".vw-sk")`, 30_000);
    await sleep(900);
    await shot("taken", DEVICES[0], "dark");
    const after = view("delivery");
    assert.deepEqual([after.version, after.origin.template_version, after.origin.state], [before.version + 1, m.template_version, "built_in"]);
    assert.notEqual(after.bundle_sha256, before.bundle_sha256);
    assert.deepEqual(view("delivery-ours"), fork, "the edited one as it was");
    await go({ kind: "views" });
    assert.deepEqual((await app.run(INDEX)).said, []);
  } finally {
    await app.close();
  }
});
