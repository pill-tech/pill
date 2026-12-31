// Screenshots of Wave M7B (the UI Quality Gate's Layer 3): Settings, Notifications with the owner's defaults (five on,
// Other asks, Agent activity and Tasks done off), and how a device and a project follow the global choice unless they
// choose for themselves. In Dark and in Light, at 1440x900 (mouse), 834x1194 and 390x844 (finger).
//   1 the list of categories as nothing was ever chosen
//   2 this device's page: every category a switch, on or off as the global choice
//   3 a project's page with its own choices (Agent activity on, Discussions done off) beside the global ones
//   4 the list again once Agent activity is turned on globally: the device still follows it
//   node test/m7b-notify-defaults-shots.mjs [out dir]     (a release pill-hub built, CHROME set)
import { mkdirSync } from "node:fs";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const out = process.argv[2] ?? "/tmp/m7b-screenshots";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VIEWPORTS = [
  [1440, 900, false],
  [834, 1194, true],
  [390, 844, true],
];
const usTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
/** Scrolls the page until the section headed `name` is at the top of what scrolls it. */
const toSection = (name) => `(() => {
  const head = [...document.querySelectorAll('.us-page h2, .us-page h3, .us-page [role=heading]')].find((e) => e.textContent.trim() === ${J(name)});
  if (!head) return false;
  head.scrollIntoView({ block: 'start' });
  return true;
})()`;
/** Each row's name and what it says, as drawn: on/off for a switch, the shown choice for a pick. */
const ROWS = `(() => [...document.querySelectorAll('.us-page .us-row.us-tog, .us-page .us-row.us-pick')].map((row) => {
  const name = row.querySelector('.us-row-n')?.textContent.trim() ?? '';
  const sw = row.querySelector('input[type=checkbox], [role=switch]');
  const said = sw ? (sw.checked ?? sw.getAttribute('aria-checked') === 'true' ? 'on' : 'off') : row.querySelector('.us-pick-v')?.textContent.trim();
  return name + '=' + said;
}))()`;
const shots = [];
const rows = {};

const app = await openApp();
try {
  const base = `http://127.0.0.1:${app.port}/`;
  const go = async (mode, hash, ready, ms = 20_000) => {
    await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}${hash}` });
    await app.until(ready, ms).catch(() => console.error(`not ready: ${hash} (${ready})`));
    await wait(900);
  };
  const shot = async (name) => {
    const path = `${out}/${name}.png`;
    await app.shot(path);
    shots.push(path);
  };
  const viewport = async (w, h, finger) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: w <= 600 });
    await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  };
  await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
  const device = await app.run(`__pill.the().status.device`);
  const projects = await app.run(`new Promise((done) => { const off = __pill.the().watchList({ kind: "project" }, (keys) => { if (keys.length) { off(); done(keys); } }); setTimeout(() => done([]), 5000); })`);
  const prj = projects[0];
  if (!prj) throw new Error("the demo has no project");
  const send = (cmd, args) => app.run(`(async () => { await __pill.the().send(${J(cmd)}, ${J(args)}).answer; return true; })()`);
  // Nothing chosen: every default. A project's own choices only (the global ones untouched).
  await send("member.set_notification_prefs", { project_overrides: { [prj]: { categories: { agent_activity: true, discussion_done: false } } } });

  for (const mode of ["ink", "paper"]) {
    for (const [w, h, finger] of VIEWPORTS) {
      await viewport(w, h, finger);
      const at = `${mode === "ink" ? "dark" : "light"}-${w}x${h}`;
      await go(mode, "#/settings/notifications", `${usTitle} === 'Notifications'`);
      if (!(await app.run(toSection("What notifies you")))) console.error(`${at}: no What notifies you`);
      await wait(300);
      rows[`${at}-1`] = await app.run(ROWS);
      await shot(`${at}-1-notifications-defaults`);
      await go(mode, `#/settings/notifications/devices/${device}`, `!!${usTitle} && ${usTitle} !== 'Notifications'`);
      await app.run(toSection("What notifies you"));
      await wait(300);
      rows[`${at}-2`] = await app.run(ROWS);
      await shot(`${at}-2-notifications-device`);
      await go(mode, `#/settings/notifications/projects/${prj}`, `!!${usTitle} && ${usTitle} !== 'Notifications'`);
      await app.run(toSection("What notifies you"));
      await wait(300);
      rows[`${at}-3`] = await app.run(ROWS);
      await shot(`${at}-3-notifications-project`);
    }
  }
  // Agent activity on globally: every device and project with no choice of its own follows it.
  await send("member.set_notification_prefs", { categories: { agent_activity: true } });
  for (const mode of ["ink", "paper"]) {
    for (const [w, h, finger] of VIEWPORTS) {
      await viewport(w, h, finger);
      const at = `${mode === "ink" ? "dark" : "light"}-${w}x${h}`;
      await go(mode, `#/settings/notifications/devices/${device}`, `!!${usTitle} && ${usTitle} !== 'Notifications'`);
      await app.run(toSection("What notifies you"));
      await wait(300);
      rows[`${at}-4`] = await app.run(ROWS);
      await shot(`${at}-4-device-follows-global-agent-activity-on`);
    }
  }
  console.log(J({ shots, rows }, null, 1));
} finally {
  await app.close();
}
