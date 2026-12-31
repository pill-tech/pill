// A device's and a project's notification switches pressed on the real app (itm_01MAESRC2W0KKSCG05QFDC3GS5, the owner's
// revision: no "Default (…)" to pick; a choice shows what is in effect and a press changes it). Under a mouse on the
// desktop 1440x900 and a finger on the iPad 834x1194 and the phone 390x844:
//   1. A device that chose nothing reads Standard; its switches read what the member chose.
//   2. A press (the row's words on a finger, the switch under a mouse) flips that row alone, where it stands: nothing
//      above it moves as Custom comes beside Preset. The record keeps it as the device's own, for the way tuned alone,
//      and a reload reads it back.
//   3. Pressed back it is still the device's own (On is kept as On); Standard lets every choice go.
//   4. A project's the same, on its own page, for both ways.
//   5. While Allow notifications is off neither page draws a switch that would read On and let nothing through: only
//      Allow notifications itself, off; pressed there, what was chosen on the page is back.
//   6. With a way switched off, its categories cannot be pressed.
//   7. Before the hub has said what it offers (its welcome held back; a page opened offline reads the same): the one
//      list, no In-app nor Push switch and no switcher; and nothing on a device's page can be pressed, so what it kept
//      for one way is never written over by a page that does not know of it.
//   8. With Push off the assistant's own sound cannot be picked either, the member's or a device's.
//
// CHROME=… node --test test/notifications-switches.test.mjs     (a release pill-hub built)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

// The ways apart are offered on Redpill alone (`features.rs`): this hub is told to, whatever its track.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "notification_channels", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const rowOf = (name) => `[...document.querySelectorAll('.us-page .us-row.us-tog')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
/** A switch's row by its name: whether it is on, whether it waits, and where it stands. */
const read = (name) => `(() => {
  const r = ${rowOf(name)};
  const s = r?.querySelector('[role=switch]');
  if (!s) return null;
  return { on: s.getAttribute('aria-checked') === 'true', busy: s.getAttribute('aria-busy') === 'true', disabled: s.disabled, y: Math.round(r.getBoundingClientRect().top) };
})()`;
/** Every switch on the page by its row's name. */
const all = `Object.fromEntries([...document.querySelectorAll('.us-page .us-row.us-tog')].map((r) => [r.querySelector('.us-row-n').textContent.trim(), r.querySelector('[role=switch]').getAttribute('aria-checked') === 'true']))`;
const preset = `({ pressed: [...document.querySelectorAll('.nt-chip[aria-pressed=true]')].map((b) => b.textContent.trim()), custom: !!document.querySelector('.nt-custom') })`;
/** No way to pick a default is left, in a picker's options either. */
const PLAIN = `(() => { const p = document.querySelector('.us-page'); return !/Default \\(|Reset to default/.test(p.textContent) && !p.querySelector('.nt-tri'); })()`;

for (const v of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`${v.name} ${v.width}x${v.height}: a device's and a project's switches keep what is pressed`, { timeout: 180_000 }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, scale: 1, signal: t.signal });
    try {
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      if (v.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device && !!__pill.the().status?.member`, 30_000);
      const device = await app.run(`__pill.the().status.device`);
      const member = await app.run(`__pill.the().status.member`);
      const project = await app.run(`new Promise((done) => { const off = __pill.the().watchList({ kind: "project" }, (keys) => { if (keys.length) { off(); done(keys[0]); } }); setTimeout(() => done(null), 8000); })`);
      assert.ok(project, "a project in the demo");
      const save = async (patch) => {
        const a = await app.run(`__pill.the().send("member.set_notification_prefs", ${J(patch)}).answer`);
        assert.equal(a.ok, true, J(a));
      };
      /** The member's choices as the record keeps them now. */
      const kept = async (what, ready) => {
        const row = `(() => { const w = (window.__me ??= (() => { const e = { row: null }; e.stop = __pill.the().watchRow("member", ${J(member)}, (r) => { e.row = r; }); return e; })()); return w.row?.notification_prefs ?? null; })()`;
        await app.until(`((p) => !!p && (${ready})(p))(${row})`, 15_000).catch(async () => assert.fail(`${what}: ${J(await app.run(row))}`));
        return app.run(row);
      };
      const open = async (hash) => {
        // A new query each time, so the app is loaded anew and reads what the hub kept.
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?n=${++loads}#/settings/notifications/${hash}` });
        await app.until(`typeof __pill !== 'undefined' && !!${title} && ${title} !== 'Not found' && !!document.querySelector('.us-page .us-sec')`, 30_000);
        await sleep(500);
      };
      let loads = 0;
      /** A real press: the switch itself under a mouse, the row's words under a finger (the whole row is the target). */
      const press = async (expression) => {
        const at = await app.run(`(async () => {
          const e = ${expression};
          if (!e) return null;
          e.scrollIntoView({ block: 'center', behavior: 'instant' });
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
          const b = e.getBoundingClientRect();
          return { x: Math.round(b.left + Math.min(b.width / 2, 60)), y: Math.round(b.top + b.height / 2) };
        })()`);
        assert.ok(at, `nothing to press: ${expression}`);
        if (v.finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...at, id: 1 }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 });
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount: 1 });
        }
      };
      /** Presses the switch named `name`: it alone flips, and its row stays where it stood. */
      const flip = async (name, to) => {
        await app.run(`(${rowOf(name)}?.scrollIntoView({ block: 'center', behavior: 'instant' }), true)`);
        await sleep(100);
        const was = await app.run(all);
        const before = await app.run(read(name));
        assert.ok(before, `${name}: a switch`);
        assert.equal(before.disabled, false, `${name}: it can be pressed`);
        assert.equal(before.on, !to, `${name}: before`);
        await press(v.finger ? `${rowOf(name)}?.querySelector('.us-row-n')` : `${rowOf(name)}?.querySelector('[role=switch]')`);
        await app.until(`((s) => !!s && s.on === ${to} && !s.busy)(${read(name)})`, 10_000);
        await sleep(200);
        assert.deepEqual(await app.run(all), { ...was, [name]: to }, `${name}: it alone flips`);
        assert.equal((await app.run(read(name))).y, before.y, `${name}: its row stays where it stood`);
      };

      /** Presses a way's own switch: the lists under it may change, so only its own answer is held to. */
      const flipWay = async (name, to) => {
        await press(v.finger ? `${rowOf(name)}?.querySelector('.us-row-n')` : `${rowOf(name)}?.querySelector('[role=switch]')`);
        await app.until(`((s) => !!s && s.on === ${to} && !s.busy)(${read(name)})`, 10_000);
      };

      // The member's own: pushed, notices and blocking asks; in the app, blocking asks alone.
      const only = (on) => Object.fromEntries(["in_app_assistant", "inbox_asks_blocking", "inbox_asks_nonblocking", "inbox_notices", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_pings", "updates"].map((k) => [k, on.includes(k)]));
      await save({ push: { categories: only(["inbox_asks_blocking", "inbox_notices"]) }, in_app: { categories: only(["inbox_asks_blocking"]) } });

      // A device: nothing chosen, so Standard, and its switches read the member's.
      await open(`devices/${device}`);
      assert.deepEqual(await app.run(preset), { pressed: ["Standard"], custom: false });
      assert.equal(await app.run(PLAIN), true, "no default to pick on a device's page");
      // The four presets stand on one line, on the narrowest phone too, each a finger wide and its words whole.
      for (const width of v.width <= 600 ? [360, v.width] : [v.width]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
        await app.until(`innerWidth === ${width}`, 5_000);
        await sleep(200);
        const chips = await app.run(`[...document.querySelectorAll('.nt-pre > .nt-chip')].map((b) => { const r = b.getBoundingClientRect(); return { top: Math.round(r.top), wide: r.width >= 44, whole: b.scrollWidth <= b.clientWidth }; })`);
        assert.equal(chips.length, 4, `${width}: four presets`);
        assert.deepEqual(chips, chips.map(() => ({ top: chips[0].top, wide: true, whole: true })), `${width}: on one line: ${J(chips)}`);
      }
      const asMember = await app.run(all);
      assert.equal(asMember.Notices, true);
      assert.equal(asMember["Tasks done"], false);

      await flip("Tasks done", true);
      assert.deepEqual(await app.run(preset), { pressed: [], custom: true }, "a choice of its own reads Custom");
      let p = await kept("the device's own", `(p) => p.device_overrides?.[${J(device)}]?.push?.categories?.task_done === true`);
      assert.deepEqual(p.device_overrides[device], { push: { categories: { task_done: true } } }, "that choice alone, for a push alone");
      await open(`devices/${device}`);
      assert.deepEqual(await app.run(all), { ...asMember, "Tasks done": true }, "read back after a reload");
      assert.deepEqual(await app.run(preset), { pressed: [], custom: true });

      await flip("Tasks done", false);
      p = await kept("pressed back", `(p) => p.device_overrides?.[${J(device)}]?.push?.categories?.task_done === false`);
      await press(`[...document.querySelectorAll('.nt-chip')].find((b) => b.textContent.trim() === 'Standard')`);
      await kept("Standard", `(p) => !p.device_overrides?.[${J(device)}]`);
      await app.until(`((s) => s.pressed.join() === 'Standard' && !s.custom)(${preset})`);
      assert.deepEqual(await app.run(all), asMember, "Standard: as the member chose again");

      // A way switched off: the list under it waits; Standard brings it back.
      await flipWay("In-app notifications", false);
      await press(`[...document.querySelectorAll('.nt-ch [data-slot=segmented-control-item], .nt-ch .u-seg > button')].find((b) => b.textContent.trim() === 'In-app')`);
      await app.until(`document.querySelector('.nt-ch .us-row-n')?.textContent.trim() === 'Off'`, 10_000);
      assert.equal((await app.run(read("Tasks done"))).disabled, true, "In-app off: its categories wait");
      await press(`[...document.querySelectorAll('.nt-chip')].find((b) => b.textContent.trim() === 'Standard')`);
      await kept("Standard again", `(p) => !p.device_overrides?.[${J(device)}]`);
      await app.until(`((s) => !!s && s.on)(${read("In-app notifications")})`, 10_000);

      // A project: each switch is its own, both ways together.
      await open(`projects/${project}`);
      assert.equal(await app.run(PLAIN), true, "no default to pick on a project's page");
      const ofProject = await app.run(all);
      assert.equal(ofProject.Notices, true, "on, for a push reaches the member");
      await flip("Notices", false);
      p = await kept("the project's own", `(p) => p.project_overrides?.[${J(project)}]?.categories?.inbox_notices === false`);
      assert.deepEqual(p.project_overrides[project], { categories: { inbox_notices: false } });
      await open(`projects/${project}`);
      assert.deepEqual(await app.run(all), { ...ofProject, Notices: false }, "read back after a reload");

      // Everything off: no switch that would read On and let nothing through, on either page.
      await save({ enabled: false });
      for (const hash of [`projects/${project}`, `devices/${device}`]) {
        await open(hash);
        assert.deepEqual(await app.run(all), { "Allow notifications": false }, `${hash}: the one switch that holds everything back`);
        assert.equal(await app.run(`document.querySelectorAll('.us-page .nt-chip').length`), 0, `${hash}: no preset either`);
        assert.equal(await app.run(`document.querySelector('.us-page .us-sec h2').textContent.trim()`), "On every device", `${hash}: how far it reaches`);
      }
      await press(v.finger ? `${rowOf("Allow notifications")}?.querySelector('.us-row-n')` : `${rowOf("Allow notifications")}?.querySelector('[role=switch]')`);
      await kept("allowed again", `(p) => p.enabled !== false`);
      await app.until(`((s) => s.pressed.join() === 'Standard')(${preset})`, 10_000);
      assert.deepEqual(await app.run(all), asMember, "a device: as it was, on the page it was pressed on");
      await app.until(`document.activeElement?.id === 'us-t'`, 5_000);
      await open(`projects/${project}`);
      assert.deepEqual(await app.run(all), { ...ofProject, Notices: false }, "what was chosen is kept");
    } finally {
      await app.close();
    }
  });
}

/** Holds what the hub offers (`features`) back from the page, in every status its worker says, until `__welcome()`. */
const HELD_WELCOME = `(() => {
  const Real = window.Worker;
  let last = null;
  let hold = true;
  const hear = new Set();
  window.Worker = class extends Real {
    addEventListener(type, fn, ...rest) {
      if (type !== 'message') return super.addEventListener(type, fn, ...rest);
      hear.add(fn);
      super.addEventListener(type, (e) => {
        if (!hold || e.data?.op !== 'status') return fn(e);
        last = e.data;
        const { features, ...status } = e.data.status;
        fn(new MessageEvent('message', { data: { ...e.data, status } }));
      }, ...rest);
    }
  };
  window.__held = () => hold && !!last?.status?.features;
  window.__welcome = () => {
    hold = false;
    for (const fn of hear) fn(new MessageEvent('message', { data: last }));
    return true;
  };
})()`;

test("before the welcome: one list, nothing of a device's page can be pressed, and what it kept for one way stays; with Push off the assistant's sound waits", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.features && !!__pill.the().status?.device && !!__pill.the().status?.member`, 30_000);
    const { device, member } = await app.run(`({ device: __pill.the().status.device, member: __pill.the().status.member })`);
    const watch = `(__pill.the().watchRow("member", ${J(member)}, (r) => { window.__me = r; }), true)`;
    const own = { push: { enabled: false }, in_app: { categories: { task_done: true } } };
    const kept = `JSON.stringify(window.__me?.notification_prefs?.device_overrides?.[${J(device)}] ?? null)`;
    const saved = await app.run(`__pill.the().send("member.set_notification_prefs", ${J({ device_overrides: { [device]: own } })}).answer`);
    assert.equal(saved.ok, true, J(saved));
    await app.run(watch);
    await app.until(`${kept} !== 'null'`, 10_000);
    const before = await app.run(kept);
    assert.deepEqual(JSON.parse(before), own);

    // The app opened anew on the device's page, the hub's welcome held back.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HELD_WELCOME });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?held=1#/settings/notifications/devices/${device}` });
    await app.until(`window.__held?.() === true && !!document.querySelector('.us-page .nt-chip') && !!${rowOf("Tasks done")}`, 30_000);
    await sleep(300);
    assert.equal(await app.run(`__pill.the().status.features === undefined`), true, "the premise: what the hub offers is not known");
    const oneList = async (where) => {
      assert.equal(await app.run(`document.querySelectorAll('.us-page .nt-ch').length`), 0, `${where}: no Push | In-app switcher`);
      const names = await app.run(`Object.keys(${all})`);
      for (const gone of ["In-app notifications", "Push notifications"]) assert.ok(!names.includes(gone), `${where}: no ${gone}`);
    };
    await oneList("a device's page");
    const controls = `[...document.querySelectorAll('.us-page :is([role=switch], select, .nt-chip)')]`;
    const [count, live] = await app.run(`[${controls}.length, ${controls}.filter((c) => !c.disabled).map((c) => c.closest('.us-row')?.textContent.trim() ?? c.textContent.trim())]`);
    assert.ok(count > 12, `the presets, the choices and the categories: ${count}`);
    assert.deepEqual(live, [], "none can be pressed");
    // Pressed all the same: nothing is sent.
    await app.run(`(() => { const p = __pill.the(); const send = p.send.bind(p); window.__sent = []; p.send = (name, ...rest) => { window.__sent.push(name); return send(name, ...rest); }; return true; })()`);
    await app.run(`(${controls}.forEach((c) => c.click()), true)`);
    await sleep(300);
    assert.deepEqual(await app.run(`window.__sent.filter((n) => n.startsWith('member.set_notification') || n.startsWith('device.'))`), []);
    // The member's own page draws the one list too.
    await app.run(`(location.hash = '#/settings/notifications', true)`);
    await app.until(`${title} === 'Notifications' && !!${rowOf("Allow notifications")}`, 10_000);
    await oneList("the area");

    // The welcome: the two ways, and the device's own choices as it kept them.
    await app.run(`window.__welcome()`);
    await app.until(`!!document.querySelector('.us-page .nt-ch') && !!${rowOf("In-app notifications")}`, 10_000);
    await app.run(`(location.hash = ${J(`#/settings/notifications/devices/${device}`)}, true)`);
    await app.until(`${title} !== 'Notifications' && !!document.querySelector('.us-page .nt-ch') && !!${rowOf("Push notifications")}`, 10_000);
    await app.run(watch);
    await app.until(`${kept} !== 'null'`, 10_000);
    assert.equal(await app.run(kept), before, "never written over");
    assert.deepEqual([(await app.run(read("Push notifications"))).on, (await app.run(read("In-app notifications"))).on], [false, true]);

    // Push off: under the switcher's Push, the assistant's own sound waits as the categories do; on, it can be picked.
    const sound = `[...document.querySelectorAll('.us-page .us-row')].find((r) => / sound$/.test(r.querySelector('.us-row-n')?.textContent.trim() ?? ''))?.querySelector('.us-row-e')`;
    const toPush = async () => {
      await app.run(`([...document.querySelectorAll('.nt-ch [data-slot=segmented-control-item], .nt-ch .u-seg > button')].find((b) => b.textContent.trim() === 'Push').click(), true)`);
      await app.until(`!!${sound}`, 10_000);
    };
    const waits = `${sound}.hasAttribute('data-disabled')`;
    const push = async (to) => {
      await app.run(`(${rowOf("Push notifications")}.querySelector('[role=switch]').click(), true)`);
      await app.until(`((s) => !!s && s.on === ${to} && !s.busy)(${read("Push notifications")})`, 10_000);
    };
    await toPush();
    assert.equal(await app.run(waits), true, "a device's");
    assert.equal((await app.run(read("Tasks done"))).disabled, true);
    await push(true);
    await app.until(`!!${sound} && !${waits}`, 10_000);
    await app.run(`(location.hash = '#/settings/notifications', true)`);
    await app.until(`${title} === 'Notifications' && !!${sound}`, 10_000);
    assert.equal(await app.run(waits), false, "the member's");
    await push(false);
    await app.until(`!!${sound} && ${waits}`, 10_000);
  } finally {
    await app.close();
  }
});
