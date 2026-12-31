// Settings, Notifications on a hub that does not offer in-app and push apart (itm_01MAESRC2W0KKSCG05QFDC3GS5): a Stable
// one, which can (`notification_channels_v1` in its welcome) and does not say `feat:notification_channels`; and one from
// before it, as an app ahead of its hub meets it. The hub is this repo's, on the Stable track; for the older one the app
// served is the built one with the feature's name changed, so the two never agree on it and the welcome leaves it out.
// Every command the page sends is kept: none may name a way (`in_app`, `push`), which an older hub drops without a word
// on the member and refuses on a device. On the desktop, the iPad and the phone:
//   1. The area: no In-app nor Push switch, no switcher; a category's switch is the one both ways share.
//   2. A device: one list, its choices whole; Standard lets them go; Push is its registration's own switch
//      (`device.set_push_meta`), there only once it has one, and the list stays in use with it off.
//   3. A project's page, the badge and a preset as ever.
//
// CHROME=… node --test test/notifications-older-hub.test.mjs     (a release pill-hub and the app built)
// OLDER_HUB_SHOTS=<dir>: a picture of each page too, Ink and (the page and a device's) Paper.

import { test } from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const FEATURE = "notification_channels";
const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
const SHOTS = process.env.OLDER_HUB_SHOTS;

/** The built app, saying another name for the feature: a hub never agrees to it. */
function olderDist() {
  const dir = mkdtempSync(join(tmpdir(), "pill-older-hub-"));
  cpSync(DIST, dir, { recursive: true });
  let changed = 0;
  for (const e of readdirSync(dir, { recursive: true, withFileTypes: true })) {
    if (!e.isFile() || !e.name.endsWith(".js")) continue;
    const at = join(e.parentPath, e.name);
    const was = readFileSync(at, "utf8");
    if (!was.includes(FEATURE)) continue;
    writeFileSync(at, was.replaceAll(FEATURE, "notification_not_said"));
    rmSync(`${at}.br`, { force: true });
    changed++;
  }
  assert.ok(changed > 0, "the built app names the feature");
  return dir;
}

const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const rowOf = (name) => `[...document.querySelectorAll('.us-page .us-row.us-tog')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const read = (name) => `(() => { const s = ${rowOf(name)}?.querySelector('[role=switch]'); return s ? { on: s.getAttribute('aria-checked') === 'true', busy: s.getAttribute('aria-busy') === 'true', disabled: s.disabled } : null; })()`;
const names = `[...document.querySelectorAll('.us-page .us-row.us-tog .us-row-n')].map((e) => e.textContent.trim())`;
const picks = `[...document.querySelectorAll('.us-page .us-row.us-pick .us-row-n')].map((e) => e.textContent.trim())`;
/** The switches of every section but Pill updates, whose Push notifications is the push of a release alone. */
const mine = `[...document.querySelectorAll('.us-page .us-sec:not([data-find="Pill updates"]) .us-row.us-tog .us-row-n')].map((e) => e.textContent.trim())`;
const switcher = `document.querySelectorAll('.us-page .nt-ch').length`;
const chip = (name) => `[...document.querySelectorAll('.nt-chip')].find((b) => b.textContent.trim() === ${J(name)})`;
const pressed = `[...document.querySelectorAll('.nt-chip[aria-pressed=true]')].map((b) => b.textContent.trim()).join()`;
const namesAWay = (v) => !!v && typeof v === "object" && Object.entries(v).some(([k, x]) => k === "in_app" || k === "push" || namesAWay(x));

// Told so by name: whatever the build's own version is, this hub offers it to nobody.
process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), PILL_HUB_FEATURES: `-${FEATURE}` });

for (const older of [false, true]) for (const v of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`${older ? "older" : "Stable"} hub, ${v.name} ${v.width}x${v.height}: one list, and only what that hub reads is sent`, { timeout: 180_000 }, async (t) => {
    const dist = older ? olderDist() : DIST;
    let app = null;
    try {
      app = await openApp({ width: v.width, height: v.height, hover: !v.finger, scale: SHOTS ? 2 : 1, dist, signal: t.signal });
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      if (v.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const welcomed = `typeof __pill !== 'undefined' && !!__pill.the().status?.features && !!__pill.the().status?.device && !!__pill.the().status?.member`;
      await app.until(welcomed, 30_000);
      const said = await app.run(`__pill.the().status.features`);
      assert.ok(said.includes("notifications_v1"), J(said));
      assert.equal(said.includes(`${FEATURE}_v1`), !older, `only an older hub cannot: ${J(said)}`);
      assert.ok(!said.some((f) => /^(feat:)?notification_not_said(_v1)?$/.test(f) || f === `feat:${FEATURE}`), `and neither offers it: ${J(said)}`);
      const { device, member } = await app.run(`({ device: __pill.the().status.device, member: __pill.the().status.member })`);
      const project = await app.run(`new Promise((done) => { const off = __pill.the().watchList({ kind: "project" }, (keys) => { if (keys.length) { off(); done(keys[0]); } }); setTimeout(() => done(null), 8000); })`);
      assert.ok(project, "a project in the demo");
      // Every command the page sends from here on, as it is sent; and the member's and the device's rows as the hub has them.
      await app.run(`(() => {
        const p = __pill.the();
        const send = p.send.bind(p);
        window.__sent = [];
        p.send = (name, args, ...rest) => { window.__sent.push([name, JSON.parse(JSON.stringify(args))]); return send(name, args, ...rest); };
        window.__rows = {};
        p.watchRow("member", ${J(member)}, (r) => { window.__rows.member = r; });
        p.watchRow("device", ${J(device)}, (r) => { window.__rows.device = r; });
        return true;
      })()`);
      const last = () => app.run(`window.__sent.at(-1) ?? null`);
      const kept = (what, ready) => app.until(`(${ready})(window.__rows.member?.notification_prefs ?? {})`, 15_000).catch(async () => assert.fail(`${what}: ${J(await app.run(`window.__rows.member?.notification_prefs ?? null`))}`));
      const open = async (path) => {
        // By its address alone, never a load: what is sent stays kept.
        await app.run(`(location.hash = ${J(`#/settings/notifications${path}`)}, true)`);
        await app.until(`location.hash.endsWith(${J(path || "/notifications")}) && !!${title} && (${J(path)} === '') === (${title} === 'Notifications') && !!document.querySelector('.us-page .us-sec')`, 20_000);
        await new Promise((r) => setTimeout(r, 400));
      };
      const flip = async (name, to) => {
        assert.deepEqual(await app.run(read(name)), { on: !to, busy: false, disabled: false }, `${name}: before`);
        await app.run(`(${rowOf(name)}.querySelector('[role=switch]').click(), true)`);
        await app.until(`((s) => !!s && s.on === ${to} && !s.busy)(${read(name)})`, 10_000);
      };
      const shot = async (what) => {
        if (!SHOTS) return;
        mkdirSync(SHOTS, { recursive: true });
        await app.shot(join(SHOTS, `${older ? "older" : "stable"}-hub-${what}-${v.name}.png`));
      };

      // The area.
      await open("");
      assert.equal(await app.run(switcher), 0, "no Push | In-app switcher");
      const main = await app.run(mine);
      for (const gone of ["In-app notifications", "Push notifications"]) assert.ok(!main.includes(gone), gone);
      for (const there of ["Allow notifications", "Quiet while you're active", "Notices", "Threads done", "Tasks done", "Agent pings"]) assert.ok(main.includes(there), there);
      await shot("main");
      await flip("Tasks done", true);
      assert.deepEqual(await last(), ["member.set_notification_prefs", { categories: { task_done: true } }]);
      await kept("the member's", `(p) => p.categories?.task_done === true`);
      await flip("Notices", false);
      assert.deepEqual(await last(), ["member.set_notification_prefs", { categories: { inbox_notices: false } }]);

      // This device: the member's choices, then one of its own.
      await open(`/devices/${device}`);
      assert.equal(await app.run(switcher), 0, "no switcher on a device's page");
      assert.equal(await app.run(pressed), "Standard");
      const own = await app.run(names);
      for (const gone of ["In-app notifications", "Push notifications"]) assert.ok(!own.includes(gone), `${gone}: no way of its own, nor a registration`);
      assert.deepEqual((await app.run(picks)).slice(0, 3), ["Badge count", "Lock-screen previews", "Sound"]);
      assert.equal((await app.run(read("Tasks done"))).on, true, "as the member chose");
      assert.equal((await app.run(read("Notices"))).on, false);
      await shot("device");
      await flip("Tasks done", false);
      assert.deepEqual(await last(), ["member.set_notification_prefs", { device_overrides: { [device]: { categories: { task_done: false } } } }]);
      await kept("the device's", `(p) => p.device_overrides?.[${J(device)}]?.categories?.task_done === false`);
      await app.until(`!!document.querySelector('.nt-custom') && ${pressed} === ''`);
      await app.run(`(${chip("Standard")}.click(), true)`);
      await kept("Standard", `(p) => !p.device_overrides?.[${J(device)}]`);
      await app.until(`${pressed} === 'Standard'`);

      // Registered for pushes (an X25519 key any phone could have), its own switch is there; off, the list is still in use.
      await app.run(`(__pill.the().registerPush({ provider: "apns", environment: "sandbox", device_token: "a1b2c3d4".repeat(8), push_public_key: "CQ" + "A".repeat(41) }), true)`);
      await app.until(`window.__rows.device?.push?.provider === 'apns' && !!${read("Push notifications")}`, 15_000);
      await flip("Push notifications", false);
      assert.deepEqual(await last(), ["device.set_push_meta", { device, enabled: false }]);
      await app.until(`window.__rows.device?.push?.enabled === false`, 10_000);
      assert.equal(await app.run(pressed), "Standard", "its choices are none still");
      assert.equal((await app.run(read("Threads done"))).disabled, false, "the list reaches the app too");
      assert.ok((await app.run(picks)).includes("Badge count"));
      await shot("device-push-off");
      await flip("Threads done", false);
      assert.deepEqual(await last(), ["member.set_notification_prefs", { device_overrides: { [device]: { categories: { thread_done: false } } } }]);
      await flip("Push notifications", true);
      assert.deepEqual(await last(), ["device.set_push_meta", { device, enabled: true }]);
      await app.run(`(${chip("Off")}.click(), true)`);
      await kept("Off", `(p) => p.device_overrides?.[${J(device)}]?.enabled === false`);
      await app.until(`${pressed} === 'Off'`);

      // A project's page.
      await open(`/projects/${project}`);
      await flip("Threads done", false);
      assert.deepEqual(await last(), ["member.set_notification_prefs", { project_overrides: { [project]: { categories: { thread_done: false } } } }]);

      const sent = await app.run(`window.__sent`);
      assert.ok(sent.length >= 9, J(sent));
      for (const [name, args] of sent) assert.equal(namesAWay(args), false, `${name} ${J(args)}`);
      assert.equal(await app.run(`/Not saved/.test(document.body.innerText)`), false, "nothing was refused");
      if (SHOTS) {
        await app.run(`__pill.the().send("member.set_notification_prefs", ${J({ device_overrides: { [device]: null } })}).answer`);
        for (const [what, path] of [["main", ""], ["device", `/devices/${device}`]]) {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper&n=${what}#/settings/notifications${path}` });
          await app.until(`${welcomed} && !!${title} && !!document.querySelector('.us-page .us-sec')`, 30_000);
          await new Promise((r) => setTimeout(r, 900));
          await shot(`${what}-paper`);
        }
      }
    } finally {
      await app?.close();
      if (older) rmSync(dist, { recursive: true, force: true });
    }
  });
}
