// Pictures for the UI Quality Gate's look by eye of the update controls (waves/active #72443, `update_controls_v2`): the
// real app on a real hub on the Redpill track, at the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a
// phone (390x844, a finger), each in Ink (Dark) and Paper (Light), at 2x. The choices are the hub's own rows, set through its
// commands; only the release on offer and how far it is downloaded are the stand-in fleet's (`__pill.fleet.fixture`), as
// a demo hub finds none. Every measure is said (`facts.json`); one that misses is said again at the end and the run
// exits 1. Not a test of the suite.
// CHROME=… node test/update-controls-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
/** The zone the hub's machine is in: what Auto-detect finds. */
const ZONE = "Asia/Dubai";
const SCALE = 2;
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REDPILL: "1" });
process.env.TZ = ZONE;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const facts = [];
const misses = [];
const shots = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}
async function shoot(app, name) {
  await wait(450);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const bytes = Buffer.from(data, "base64");
  writeFileSync(join(out, `${name}.png`), bytes);
  const [w, h, innerW, innerH] = [bytes.readUInt32BE(16), bytes.readUInt32BE(20), ...(await app.run(`[innerWidth, innerHeight]`))];
  hold(name, "drawn at 2x", w === innerW * SCALE && h === innerH * SCALE, [w, h]);
  shots.push({ name: `${name}.png`, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") });
}
async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${name}: did not draw (${String(e.message).slice(0, 300)})`);
    console.log(`MISS ${name}: did not draw: ${String(e.message).slice(0, 300)}`);
  }
}

const sec = (name) => `document.querySelector(${J(`.us-page section[data-sec-name="${name}"]`)})`;
/** A section's rows: each name with what its end says (a switch's state, a select's words, a value). */
const ROWS = (name) => `[...(${sec(name)}?.querySelectorAll('.us-rows > li') ?? [])].map((li) => {
  const sw = li.querySelector('[role=switch]');
  return [li.querySelector('.us-row-n')?.textContent.trim() ?? '', sw ? (sw.getAttribute('aria-checked') === 'true' ? 'on' : 'off') : (li.querySelector('.us-row-v')?.textContent.trim() ?? '')];
})`;
const SIDEWAYS = `(() => {
  const vw = document.documentElement.clientWidth;
  const past = [...document.querySelectorAll('.us-page *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width && r.right > vw + 0.5; }).slice(0, 5).map((e) => String(e.className || e.tagName));
  return { doc: document.documentElement.scrollWidth - vw, past };
})()`;
/** Every control a finger presses in a section, at least 44 tall, what a press reaches past its box counted (Advanced's name). */
const SHORT = (name) => `[...(${sec(name)}?.querySelectorAll('button, select, .us-tog') ?? [])].filter((e) => e.getClientRects().length && !e.closest('.us-tog button')).map((e) => [String(e.className).slice(0, 30), Math.round(e.getBoundingClientRect().height - (e.matches('.upx-b') ? 2 * parseFloat(getComputedStyle(e, '::after').top) : 0))]).filter(([, h]) => h < 44)`;
/** A section's head as it is drawn: its type, its case, its colour, and the room under it down to its rows. */
const HEAD = (name) => `(() => {
  const s = ${sec(name)}, h = s.querySelector('.us-sec-h > h2'), words = h.querySelector('.upx-n') ?? h, c = getComputedStyle(words);
  const range = document.createRange(); range.selectNodeContents(words);
  return { type: [c.fontSize, c.fontWeight, c.lineHeight, c.letterSpacing, c.textTransform, c.color].join(' '), under: Math.round(s.querySelector('.us-rows').getBoundingClientRect().top - range.getBoundingClientRect().bottom) };
})()`;
/** The page's sections in order. */
const ORDER = `[...document.querySelectorAll('.us-page section[data-sec-name]')].map((s) => s.dataset.secName)`;
/** The words under a row of a section. */
const LINE = (name, row) => `[...(${sec(name)}?.querySelectorAll('.us-rows > li') ?? [])].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(row)})?.querySelector('.us-row-s')?.textContent.trim() ?? null`;
/** Whether all of an element stands in the window. */
const IN_FRAME = (el) => `(() => { const r = (${el})?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`;
const OFFER = `document.querySelector('.us-page section.upv')`;
const UPDATE = `[...(${OFFER}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Update')`;
/** The page from its top, never scrolled to Advanced. */
const TOP = `(() => { for (let e = document.querySelector('.us-page .us-col'); e; e = e.parentElement) e.scrollTop = 0; return true; })()`;
const TOAST = `[...document.querySelectorAll('[data-update]')].map((e) => e.dataset.update)`;
const WARM = `/\\bwarm(ed|ing)?\\b/i.test(document.body.innerText)`;
const same = (a, b) => J(a) === J(b);

const app = await openApp({ width: 1440, height: 900, scale: SCALE });
try {
  const device = rows(app.hub, "device").find((d) => !d.revoked);
  const project = rows(app.hub, "project").find((p) => p.state !== "archived");
  const auto = (args) => cmd(app.hub, "workspace.set_auto_update", args);
  const prefs = (args) => cmd(app.hub, "member.set_notification_prefs", args);
  // The hub skips a command that changes nothing: each start is put from another state.
  const reset = () => {
    auto({ auto_update: "off", schedule: { timing: "immediately" }, auto_download: false });
    cmd(app.hub, "workspace.set_timezone", { timezone: "UTC" });
    prefs({ updates_in_app: true, categories: { updates: false } });
  };
  for (const [view, width, height, finger] of VIEWS) {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: finger, maxTouchPoints: 5 });
    const [hover, pointer] = finger ? ["none", "coarse"] : ["hover", "fine"];
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "pointer", value: pointer }, { name: "any-hover", value: hover }, { name: "any-pointer", value: pointer }] });
    for (const m of ["ink", "paper"]) {
      const tag = (s) => `${s}-${view}-${m === "ink" ? "dark" : "light"}`;
      reset();
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(m)} && !!document.querySelector('.col, .main')`, 30_000);
      await wait(400);
      const open = async (hash, ready) => {
        await app.run(`(location.hash = ${J(hash)}, true)`);
        await app.until(ready, 15_000);
      };
      const plain = async (at, ...sections) => {
        const side = await app.run(SIDEWAYS);
        hold(at, "nothing sideways", side.doc <= 0 && !side.past.length, side);
        hold(at, "never says warm", !(await app.run(WARM)), null);
        if (finger) for (const s of sections) hold(at, `${s}: every control at least 44 tall`, !(await app.run(SHORT(s))).length, await app.run(SHORT(s)));
      };
      const unfold = `(() => { const b = ${sec("Advanced")}.querySelector('.upx-b'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`;

      // 1a. Updates with every default: Advanced folded.
      await attempt(tag("1a-updates-defaults"), async () => {
        const at = tag("1a-updates-defaults");
        await app.run(`__pill.fleet.fixture({ state: "none", redpill: true })`);
        await open("#/settings/updates", `!!${sec("Advanced")}`);
        const version = await app.run(ROWS("Version"));
        hold(at, "Auto-update Off, then Notifications In-app", same(version.slice(-2), [["Auto-update", "Off"], ["Notifications", "In-app"]]), version);
        hold(at, "Advanced folded", (await app.run(ROWS("Advanced"))).length === 0, null);
        await plain(at, "Version", "Advanced");
        await shoot(app, at);
      });
      // 1b. Advanced open on the defaults: the schedule waits on Auto-update.
      await attempt(tag("1b-advanced-auto-update-off"), async () => {
        const at = tag("1b-advanced-auto-update-off");
        await app.run(unfold);
        await app.until(`(${ROWS("Advanced")}).length === 2`, 5_000);
        const list = await app.run(ROWS("Advanced"));
        hold(at, "Immediately, and downloads off", same(list, [["Auto-update schedule", "Immediately"], ["Download updates automatically", "off"]]), list);
        const [head, other] = [await app.run(HEAD("Advanced")), await app.run(HEAD("Version"))];
        hold(at, "Advanced's name drawn as Version's is", head.type === other.type, [head.type, other.type]);
        hold(at, "the same room under both (≤1px)", Math.abs(head.under - other.under) <= 1, [head.under, other.under]);
        hold(at, "what it needs said", (await app.run(LINE("Advanced", "Auto-update schedule"))) === "Needs Auto-update", null);
        hold(at, "the schedule disabled", await app.run(`${sec("Advanced")}.querySelector('select').disabled`), null);
        await plain(at, "Advanced");
        await shoot(app, at);
      });
      // A release offered, from the top of the page: the title, the version and Update in frame, Advanced last.
      const offered = async (at) => {
        await app.run(TOP);
        hold(at, "Advanced last", (await app.run(ORDER)).at(-1) === "Advanced", await app.run(ORDER));
        hold(at, "the version offered in frame", await app.run(IN_FRAME(`${OFFER}?.querySelector('h2')`)), null);
        hold(at, "Update in frame, and pressable", (await app.run(IN_FRAME(UPDATE))) && !(await app.run(`${UPDATE}.disabled`)), null);
        await plain(at, "Advanced");
        await app.run(TOP);
        await shoot(app, at);
      };
      const download = (d) => app.run(`__pill.fleet.fixture(${J({ state: "available", redpill: true, download: d })})`);
      const says = (d, installs) => app.until(`${OFFER}?.querySelector('[data-download]')?.textContent === ${J(d)} && ${OFFER}.querySelector('[data-schedule]')?.textContent === ${J(installs)}`, 10_000);
      // 1c. A release downloaded, to be installed at night.
      await attempt(tag("1c-ready-at-night"), async () => {
        const at = tag("1c-ready-at-night");
        auto({ auto_update: "all", schedule: { timing: "night" }, auto_download: true });
        prefs({ categories: { updates: true } });
        await download({ state: "ready", ready: 2, bytes_done: 9, bytes_total: 9 });
        await says("Ready to install", "At night · 02:00–05:00");
        await app.until(`(${ROWS("Version")}).at(-1)[1] === 'In-app · Push'`, 10_000);
        const list = await app.run(`[...${OFFER}.querySelectorAll('.us-row-n')].map((e) => e.textContent.trim())`);
        hold(at, "Installs, never Schedule", list.includes("Installs") && !list.includes("Schedule"), list);
        const rowsOf = (await app.run(ROWS("Advanced"))).map(([n]) => n);
        hold(at, "the zone a line, never a row", same(rowsOf, ["Auto-update schedule", "Download updates automatically"]) && (await app.run(LINE("Advanced", "Auto-update schedule"))) === "In UTC", rowsOf);
        await offered(at);
      });
      // 1d. Custom hours, and the download under way.
      await attempt(tag("1d-custom-downloading"), async () => {
        const at = tag("1d-custom-downloading");
        auto({ schedule: { timing: "custom", start_minute: 1380, end_minute: 60 } });
        await download({ state: "downloading", ready: 1, bytes_done: 42, bytes_total: 100 });
        await says("Downloading · 42%", "23:00–01:00");
        const list = await app.run(ROWS("Advanced"));
        hold(at, "From and Until", same(list.slice(0, 3), [["Auto-update schedule", "Custom"], ["From", "23:00"], ["Until", "01:00"]]), list);
        await offered(at);
      });
      // 1e. A download that failed, and why.
      await attempt(tag("1e-download-failed"), async () => {
        const at = tag("1e-download-failed");
        await download({ state: "failed", code: "no_space" });
        await says("Failed", "23:00–01:00");
        hold(at, "why", (await app.run(`${OFFER}.querySelector('[data-download]').closest('li').textContent`)).includes("Not enough free disk space"), null);
        await offered(at);
      });
      // 1f. The workspace's zone detected: its name, never "Auto-detect" nor "This hub's zone". The page opened anew
      // with a schedule set: Advanced stands open by itself.
      await attempt(tag("1f-open-on-arrival-zone-detected"), async () => {
        const at = tag("1f-open-on-arrival-zone-detected");
        cmd(app.hub, "workspace.set_timezone", { timezone: "auto" });
        auto({ schedule: { timing: "night" } });
        await app.run(`__pill.fleet.fixture({ state: "none", redpill: true })`);
        // The app has the row before the page is opened anew: that is when it is decided.
        await app.until(`(${ROWS("Advanced")})[0]?.[1] === 'At night · 02:00–05:00'`, 10_000);
        await open("#/settings/general", `document.querySelector('.us-page #us-t')?.textContent === 'General'`);
        await open("#/settings/updates", `(${ROWS("Advanced")}).length === 2`);
        hold(at, "Advanced open, nothing pressed", (await app.run(`${sec("Advanced")}.querySelector('.upx-b').getAttribute('aria-expanded')`)) === "true", null);
        await app.until(`(${LINE("Advanced", "Auto-update schedule")}) === ${J(`In ${ZONE}`)}`, 10_000);
        hold(at, "the zone found, by name", true, await app.run(LINE("Advanced", "Auto-update schedule")));
        await plain(at, "Advanced");
        await app.run(TOP);
        await shoot(app, at);
      });
      // 1g. An update under way: its progress first, Advanced still last.
      await attempt(tag("1g-updating"), async () => {
        const at = tag("1g-updating");
        await app.run(`__pill.fleet.fixture({ state: "rolling", redpill: true, progress: true, nodes: 4, away: false })`);
        await app.until(`!!document.querySelector('.us-page [data-progress]') && !!${sec("Machines")}`, 10_000);
        const order = await app.run(ORDER);
        hold(at, "Advanced last, after Machines", order.at(-1) === "Advanced" && order.at(-2) === "Machines", order);
        await plain(at, "Advanced");
        await app.run(`${sec("Advanced")}.scrollIntoView({ block: 'end' })`);
        await shoot(app, at);
      });
      // 2. Notifications: Pill updates, as a member finds it.
      await attempt(tag("2-notifications"), async () => {
        const at = tag("2-notifications");
        reset();
        await app.run(`__pill.fleet.clear()`);
        await open("#/settings/notifications", `(${ROWS("Pill updates")}).length === 2`);
        await app.until(`(${ROWS("Pill updates")})[1][1] === 'off'`, 10_000);
        const list = await app.run(ROWS("Pill updates"));
        hold(at, "In-app alerts on, Push notifications off", same(list, [["In-app alerts", "on"], ["Push notifications", "off"]]), list);
        hold(at, "no words under either", (await app.run(LINE("Pill updates", "In-app alerts"))) === null && (await app.run(LINE("Pill updates", "Push notifications"))) === null, null);
        hold(at, "not listed twice", !(await app.run(ROWS("What notifies you"))).some(([n]) => n === "Pill updates"), null);
        await app.run(`${sec("Pill updates")}.scrollIntoView({ block: 'center' })`);
        await plain(at, "Pill updates");
        await shoot(app, at);
      });
      // 3. A device's own choice of it.
      await attempt(tag("3-device"), async () => {
        const at = tag("3-device");
        await open(`#/settings/notifications/devices/${device.id}`, `(${ROWS("What notifies you")}).some(([n]) => n === 'Pill updates')`);
        const row = (await app.run(ROWS("What notifies you"))).find(([n]) => n === "Pill updates");
        hold(at, "Pill updates follows the member's Off", row[1] === "Default (Off)", row);
        await app.run(`[...${sec("What notifies you")}.querySelectorAll('li')].at(-1).scrollIntoView({ block: 'end' })`);
        await plain(at, "What notifies you");
        await shoot(app, at);
      });
      // 4. Never a project's.
      await attempt(tag("4-project"), async () => {
        const at = tag("4-project");
        await open(`#/settings/notifications/projects/${project.id}`, `(${ROWS("What notifies you")}).length > 3`);
        const names = (await app.run(ROWS("What notifies you"))).map(([n]) => n);
        hold(at, "no Pill updates", !names.includes("Pill updates"), names);
        await app.run(`${sec("What notifies you")}.scrollIntoView({ block: 'start' })`);
        await plain(at);
        await shoot(app, at);
      });
      // 5. The app's own word of a release: said, and not said once turned off; "Update ready" either way.
      await attempt(tag("5a-toast-on"), async () => {
        await open("#/", `!!document.querySelector('.col, .main') && !document.querySelector('.us-page')`);
        await app.run(`__pill.fleet.fixture({ state: "available", redpill: true })`);
        await app.until(`(${TOAST}).includes('available')`, 10_000);
        await shoot(app, tag("5a-toast-on"));
      });
      await attempt(tag("5b-toast-off"), async () => {
        const at = tag("5b-toast-off");
        prefs({ updates_in_app: false });
        await app.until(`!(${TOAST}).length`, 10_000);
        await wait(400);
        hold(at, "nothing said", !(await app.run(TOAST)).length, await app.run(TOAST));
        await shoot(app, at);
        await app.run(`(__pill.showUpdate("0.4.0"), true)`);
        await app.until(`(${TOAST}).includes('ready')`, 10_000);
        hold(at, "Update ready is still said", true, null);
        await app.run(`(__pill.showUpdate(null), true)`);
      });
      await app.run(`__pill.fleet.clear()`);
    }
  }
} finally {
  await app.close();
}

writeFileSync(join(out, "facts.json"), J({ facts, shots, misses }, null, 1));
console.log(`\n${shots.length} pictures in ${out}`);
if (misses.length) {
  console.log(`\n${misses.length} missed:\n${misses.join("\n")}`);
  process.exit(1);
}
