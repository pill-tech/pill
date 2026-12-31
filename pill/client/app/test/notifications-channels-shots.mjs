// Screenshots of in-app and push apart and swipe-up toasts (itm_01MAESRC2W0KKSCG05QFDC3GS5), for the UI Quality Gate's
// Layer 2 visual audit, on the real app: Ink and Paper at 1440x900 (mouse), the iPad upright 834x1194 and on its side
// 1194x834 and the phone 390x844 (finger). Settings, Notifications with the owner's own choices (in the app blocking
// asks alone; pushed, blocking and other asks; another device Off): the page (Push tuned, then In-app), its Devices,
// this device's page (Push, then In-app), another device's (Off; an iPad paired for it where the demo has none), a
// project's (a regression look), and the live toast overlay at rest, mid swipe up and with its Details open. Each page
// is opened by its row, as a person does, and held to starting at its top with its choices whole, plain switches and
// direct choices with no "Default (…)" anywhere (the owner's revision), every row of a list as high as the others; the
// toast in the hand to being opaque: any fault fails the run. Last, this device as it starts (Standard pressed) and with
// its In-app off (the list under it dimmed), and with Allow notifications off all three pages: the main one dimmed, a
// device's and a project's with that one switch alone.
//   node test/notifications-channels-shots.mjs [out dir]     (a release pill-hub built, CHROME set)
import { mkdirSync } from "node:fs";
import { openApp } from "./browser.mjs";

// The ways apart are offered on Redpill alone (`features.rs`): this hub is told to, whatever its track.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "notification_channels", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });

const J = JSON.stringify;
const out = process.argv[2] ?? "/tmp/notifications-channels-shots";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VIEWPORTS = [
  ["desktop", 1440, 900, false],
  ["ipad", 834, 1194, true],
  ["ipad-landscape", 1194, 834, true],
  ["phone", 390, 844, true],
];
const usTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
/** Presses the In-app (or Push) part of the first Push | In-app switcher on the page. */
const tune = (name) => `(() => { const b = [...document.querySelectorAll('.nt-ch [data-slot=segmented-control-item], .nt-ch .u-seg > button')].find((e) => e.textContent.trim() === ${J(name)}); b?.click(); return !!b; })()`;
/** Scrolls the page so the section named `name` is at the top of whatever scrolls it. */
const toSection = (name) => `(() => {
  const head = [...document.querySelectorAll('.us-page h2, .us-page h3, .us-page [role=heading]')].find((e) => e.textContent.trim() === ${J(name)});
  head?.scrollIntoView({ block: 'start' });
  return !!head;
})()`;
/** Opens a page of the area as a person does: its row pressed, from as far down the page as the row is (Devices, Projects). */
const press = (key) => `(() => { const b = [...document.querySelectorAll('.us-page [data-detail-key=' + CSS.escape(${J(key)}) + ']')].at(-1); b?.scrollIntoView({ block: 'center', behavior: 'instant' }); b?.click(); return !!b; })()`;
/** What does not fit: a choice's words cut in their segment, rows of a list uneven, the page wider than its frame. */
const FIT = `(() => {
  const bad = [];
  for (const s of document.querySelectorAll('.us-page .nt-segrow .u-seg')) {
    const parts = [...s.children].filter((e) => e.tagName === 'BUTTON');
    for (const e of parts) {
      const r = document.createRange();
      r.selectNodeContents(e);
      const w = r.getBoundingClientRect().width;
      if (w > e.clientWidth - 6) bad.push(e.textContent + ' ' + Math.round(w) + ' in ' + e.clientWidth);
    }
  }
  // One line each, a switch's row and a choice's stand as high as each other in a list.
  for (const l of document.querySelectorAll('.us-page .nt-list .us-rows')) {
    const rows = [...l.querySelectorAll('.us-row:is(.us-tog, .us-pick)')].filter((e) => !e.querySelector('.us-row-s'));
    const high = [...new Set(rows.map((e) => Math.round(e.getBoundingClientRect().height)))];
    if (high.length > 1) bad.push('rows ' + high.join(' and ') + ' high in one list');
  }
  // A device's presets on one line.
  const tops = new Set([...document.querySelectorAll('.us-page .nt-pre > .nt-chip')].map((e) => Math.round(e.getBoundingClientRect().top)));
  if (tops.size > 1) bad.push('presets on ' + tops.size + ' lines');
  const body = document.querySelector('.us-page > .u-body');
  for (const e of [body, body.closest('.main')]) if (e && e.scrollWidth > e.clientWidth) bad.push('page ' + e.scrollWidth + ' in ' + e.clientWidth);
  return bad;
})()`;
/**
 * What a device's page or a project's must never hold again (the owner's revision): a "Default (…)" option, in a
 * picker's options too, or a three-way row; and, where it has on/off rows (`needSwitch`), they are switches.
 */
const PLAIN = (needSwitch) => `(() => {
  const bad = [];
  const page = document.querySelector('.us-page');
  if (!page) return ['no page'];
  if (page.textContent.includes('Default (')) bad.push('a Default (…) on the page');
  for (const o of page.querySelectorAll('option')) if (o.textContent.includes('Default (')) bad.push('a Default (…) option: ' + o.textContent.trim());
  if (page.querySelector('.nt-tri')) bad.push('a three-way row left');
  if (/Reset to default/.test(page.textContent)) bad.push('a Reset to default left');
  if (${needSwitch} && !page.querySelector('.us-row.us-tog')) bad.push('no switch on the page');
  return bad;
})()`;
/** How far down the page is: it scrolls in the pane around it (`.main`), or in its own body. */
const TOP = `(() => { const b = document.querySelector('.us-page > .u-body'); return Math.round(Math.max(b.scrollTop, b.closest('.main')?.scrollTop ?? 0)); })()`;
const shots = [];
/** What a view got wrong, said at the end: the run fails on any. */
const faults = [];

const app = await openApp({ scale: 2 });
try {
  const base = `http://127.0.0.1:${app.port}/`;
  const go = async (mode, hash, ready, ms = 20_000) => {
    await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}${hash}` });
    await app.until(ready, ms).catch(() => console.error(`not ready: ${hash} (${ready})`));
    await wait(900);
  };
  /** A page of the area opened from the area's own, its row pressed: it starts at its top and all of it fits. */
  const open = async (mode, at, key, title, { switches = "own" } = {}) => {
    await go(mode, "#/settings/notifications", `${usTitle} === 'Notifications'`);
    const from = await app.run(`(async () => { [...document.querySelectorAll('.us-page [data-detail-key]')].at(-1)?.scrollIntoView({ block: 'center', behavior: 'instant' }); await new Promise((r) => setTimeout(r, 200)); return ${TOP}; })()`);
    if (!(from > 100)) faults.push(`${at}: the page was not scrolled before ${title}: ${from}`);
    if (!(await app.run(press(key)))) faults.push(`${at}: no row for ${title}`);
    await app.until(`!!${usTitle} && ${usTitle} !== 'Notifications'`, 20_000).catch(() => faults.push(`${at}: ${title} did not open`));
    await wait(900);
    const top = await app.run(TOP);
    if (top !== 0) faults.push(`${at}: ${title} opened ${top}px down`);
    await fits(`${at} ${title}`);
    await plain(`${at} ${title}`, switches !== "none");
    // `none`: no switch at all (a device that is Off). `allow`: only the one that holds everything back.
    const drawn = await app.run(`[...document.querySelectorAll('.us-page .us-row.us-tog .us-row-n')].map((e) => e.textContent.trim()).join()`);
    if ((switches === "none" && drawn) || (switches === "allow" && drawn !== "Allow notifications")) faults.push(`${at} ${title}: a switch that changes nothing: ${drawn}`);
  };
  const plain = async (what, needSwitch = true) => {
    for (const f of await app.run(PLAIN(needSwitch))) faults.push(`${what}: ${f}`);
  };
  const fits = async (what) => {
    for (const f of await app.run(FIT)) faults.push(`${what}: ${f}`);
  };
  const shot = async (name) => {
    const path = `${out}/${name}.png`;
    await app.shot(path);
    shots.push(path);
  };
  await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
  // The list as it stands once it has so many; it may be said before `watchList` has returned.
  const keysOf = (kind, least = 1) => app.run(`new Promise((done) => { let off = () => {}; const end = (keys) => { done(keys); setTimeout(() => off()); }; off = __pill.the().watchList({ kind: ${J(kind)} }, (keys) => { if (keys.length >= ${least}) end(keys); }); setTimeout(() => end([]), 5000); })`);
  const device = await app.run(`__pill.the().status.device`);
  const devices = await keysOf("device");
  let other = devices.find((d) => d !== device) ?? null;
  // A second device to show Off: an iPad paired for it where the demo has only this one.
  if (!other) {
    const paired = await app.run(`__pill.the().send("device.pair", { name: "iPad", public_key: "sha256:${"ef".repeat(32)}" }).answer`);
    console.log(`paired ${J(paired)}`);
    const again = await keysOf("device", 2);
    other = again.find((d) => d !== device) ?? null;
  }
  const projects = await keysOf("project");
  const prj = projects[0];
  const only = (keys) => Object.fromEntries(["in_app_assistant", "inbox_asks_blocking", "inbox_asks_nonblocking", "inbox_notices", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_pings"].map((k) => [k, keys.includes(k)]));
  // The owner's own: in the app blocking asks alone; pushed, blocking and other asks; another device (the iPad) Off;
  // this device's in-app notifications on with Tasks done too.
  const answer = await app.run(`(async () => {
    const a = await __pill.the().send("member.set_notification_prefs", {
      in_app: { categories: ${J(only(["inbox_asks_blocking"]))} },
      push: { categories: ${J(only(["inbox_asks_blocking", "inbox_asks_nonblocking"]))} },
      device_overrides: { ${J(device)}: { in_app: { categories: { task_done: true } } }${other ? `, ${J(other)}: { enabled: false }` : ""} },
    }).answer;
    return a;
  })()`);
  console.log(`prefs ${J(answer)}`);

  for (const mode of ["ink", "paper"]) {
    for (const [name, w, h, finger] of VIEWPORTS) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: w <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      const at = `${mode}-${name}-${w}x${h}`;
      await go(mode, "#/settings/notifications", `${usTitle} === 'Notifications'`);
      const down = await app.run(TOP);
      if (down !== 0) faults.push(`${at}: Notifications opened ${down}px down`);
      await shot(`${at}-1-notifications`);
      await app.run(toSection("What notifies you"));
      await wait(300);
      await shot(`${at}-2-notifications-push`);
      if (!(await app.run(tune("In-app")))) console.error(`${at}: no In-app part to press`);
      await wait(400);
      await fits(`${at} In-app`);
      await shot(`${at}-3-notifications-in-app`);
      await app.run(toSection("Devices"));
      await wait(300);
      await shot(`${at}-4-notifications-devices`);
      await open(mode, at, `notify-device:${device}`, "this device");
      await shot(`${at}-5-device`);
      await app.run(toSection("What notifies you"));
      await wait(300);
      await shot(`${at}-6-device-push`);
      if (await app.run(tune("In-app"))) {
        await wait(400);
        await plain(`${at} this device In-app`);
        await shot(`${at}-7-device-in-app`);
      } else console.error(`${at}: the device page has no In-app part`);
      if (other) {
        await open(mode, at, `notify-device:${other}`, "the other device", { switches: "none" });
        await shot(`${at}-8-other-device-off`);
      } else console.error(`${at}: no other device in the demo: 8 skipped`);
      if (prj) {
        await open(mode, at, `notify-project:${prj}`, "a project");
        await shot(`${at}-9-project`);
      }
      // The live toast overlay: an in-app notification as the runtime says one (an ask, a thread done), at rest, then
      // held mid swipe up.
      await go(mode, "#/", `typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`);
      await app.run(`(() => {
        __pill.toast({ id: "notify-thread:demo", icon: "i-check", text: "Release notes drafted", subtitle: "Done", duration: 600000, actions: [{ label: "Open", primary: true, run: () => {} }] });
        __pill.toast({ id: "push-ask-demo", icon: "i-ask", text: "Publish the build?", subtitle: "Blocking ask from Hive in Pill", duration: 600000, actions: [{ label: "Answer", primary: true, run: () => {} }, { label: "Open thread", phoneLabel: "Thread", quiet: true, run: () => {} }] });
        return true;
      })()`);
      await wait(900);
      await shot(`${at}-10-toasts`);
      const from = await app.run(`(() => { const e = document.querySelector('.u-toast-item[data-toast="push-ask-demo"] .u-toast-body'); if (!e) return null; const r = e.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + Math.min(r.height / 2, 12)) }; })()`);
      if (from) {
        const kind = finger ? "touch" : "mouse";
        const to = { x: from.x + 2, y: Math.max(1, from.y - 30) };
        if (kind === "touch") {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...from, id: 1 }] });
          for (let i = 1; i <= 4; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: from.x + 2, y: from.y - Math.round(((from.y - to.y) * i) / 4), id: 1 }] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...from });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "left", buttons: 1, clickCount: 1 });
          for (let i = 1; i <= 4; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: from.x + 2, y: from.y - Math.round(((from.y - to.y) * i) / 4), button: "left", buttons: 1 });
        }
        await wait(200);
        const held = await app.run(`(() => { const e = document.querySelector('.u-toast-item[data-toast="push-ask-demo"]'); return { dragging: e?.dataset.dragging ?? null, opacity: e ? getComputedStyle(e).opacity : null }; })()`);
        if (held.dragging !== "1" || held.opacity !== "1") faults.push(`${at}: the toast in the hand ${J(held)}`);
        await shot(`${at}-11-toast-mid-swipe`);
        // Let go short and slowly: it settles back in place, and the next view starts clean.
        await wait(600);
        if (kind === "touch") await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        else await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...to, button: "left", buttons: 0, clickCount: 1 });
      }
      await app.run(`(document.querySelectorAll('.u-toasts .u-toast-x').forEach((x) => x.click()), true)`);
      await wait(400);
      // A toast with its Details open: the summary and the trace's mono block under it.
      await app.run(`(() => {
        __pill.toast({ id: "notify-fault-demo", icon: "i-warn", tone: "fault", text: "Build failed", subtitle: "Release check", duration: 600000, details: { summary: "The connect-matrix gate exited 1.", code: "error[E0599]: no method named \`badge_of\` found\\n  --> crates/hub/src/notifications.rs:1370:42\\n   |\\n1370 |     let allow = |device| badge_of(device);\\n   |                          ^^^^^^^^ not found" }, actions: [{ label: "Open", primary: true, run: () => {} }] });
        return true;
      })()`);
      await wait(600);
      const opened = await app.run(`(() => { const b = document.querySelector('.u-toast-item[data-toast="notify-fault-demo"] .u-toast-det-toggle'); b?.click(); return !!b; })()`);
      if (!opened) console.error(`${at}: no Details to open`);
      await wait(700);
      if (!(await app.run(`!!document.querySelector('.u-toast-item[data-toast="notify-fault-demo"] pre.u-toast-details-code')`))) console.error(`${at}: Details open with no trace`);
      await shot(`${at}-12-toast-details-open`);
      await app.run(`(document.querySelectorAll('.u-toasts .u-toast-x').forEach((x) => x.click()), true)`);
      await wait(400);
      // This device with no choice of its own, then with its In-app switched off, then its choices as they were.
      const mine = (over) => app.run(`__pill.the().send("member.set_notification_prefs", { device_overrides: { ${J(device)}: ${J(over)} } }).answer`);
      await mine(null);
      await open(mode, at, `notify-device:${device}`, "this device as it starts");
      if ((await app.run(`document.querySelector('.nt-chip[aria-pressed=true]')?.textContent.trim()`)) !== "Standard") faults.push(`${at}: a device that chose nothing is not Standard`);
      await shot(`${at}-13-device-standard`);
      await mine({ in_app: { enabled: false } });
      await open(mode, at, `notify-device:${device}`, "this device, In-app off");
      await app.run(tune("In-app"));
      await app.run(toSection("What notifies you"));
      await wait(400);
      if (await app.run(`[...document.querySelectorAll('.us-page .nt-ch')].at(-1).closest('.us-rows').querySelectorAll('[role=switch]:not(:disabled)').length`)) faults.push(`${at}: a category to press while its way is off`);
      await shot(`${at}-14-device-in-app-off`);
      await mine({ in_app: { categories: { task_done: true } } });
      // Everything off: a device's page and a project's say so.
      const allow = (on) => app.run(`__pill.the().send("member.set_notification_prefs", { enabled: ${on} }).answer`);
      await allow(false);
      await go(mode, "#/settings/notifications", `${usTitle} === 'Notifications'`);
      await shot(`${at}-17-notifications-all-off`);
      await open(mode, at, `notify-device:${device}`, "this device, everything off", { switches: "allow" });
      await shot(`${at}-15-device-all-off`);
      if (prj) {
        await open(mode, at, `notify-project:${prj}`, "a project, everything off", { switches: "allow" });
        await shot(`${at}-16-project-all-off`);
      }
      await allow(true);
      // Out of Settings, so the next view opens the area anew: from a project's page it is a step back, to that row.
      await go(mode, "#/", `typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`);
    }
  }
  console.log(J(shots, null, 1));
  console.log(`faults: ${faults.length ? `\n${faults.join("\n")}` : "none"}`);
  if (faults.length) process.exitCode = 1;
} finally {
  await app.close();
}
