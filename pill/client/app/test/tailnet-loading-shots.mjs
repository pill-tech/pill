// Pictures of a hub reached at its tailnet address and the waits on the way (waves/active #30264, UI Quality Gate
// L2/L3): Desktop 1440x900 (mouse), Tablet 834x1194 and Phone 390x844 (touch, coarse pointer), Ink (dark) and Paper
// (light). Not a test: what each picture measured (a hairline drawn, no status dot, the words said) is written to
// notes.json beside it.
//
//   - the sign-in page asking an address (`signin-connecting`): "Connecting…" on its button and a hairline under it;
//   - the sign-in page on an https origin given the pairing link `http://100.64.0.10:7420/#k=…` (`signin-mixed`): the
//     mixed-content fault under that address, said as it is, never "No answer" (the app is served at
//     `https://pill.test/` through the browser's Fetch domain);
//   - a pairing link opened (`pairing-connecting`, "Connecting") and waiting on a signed-in device
//     (`pairing-waiting`, "Waiting for approval"): a hairline, never the old pulsing dot;
//   - Settings, Devices, "Pair a device" while its link is made (`pair-loading`), and the setup guide's PairBox
//     (`pairbox-loading`): "Generating pairing link…" in a frame the code's own size;
//   - Places, "Add machine" while its join command is made (`join-loading`): "Generating join command…";
//   - Settings, Devices, Connections with a way at the tailnet address (`connections-tailnet`).
//
// CHROME=… node test/tailnet-loading-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { J, KEY, SECURE, STANDINS, TAIL, gate, typeAndSubmit, wait } from "./tailnet-gate.mjs";

const out = resolve(process.argv[2] ?? "shots/tailnet-loading");
mkdirSync(out, { recursive: true });
const notes = [];

const DEVICES = [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
];

/** What a picture shows of this wave: hairlines drawn, any dot, the status words, overflow. */
const MEASURE = `(() => {
  const vis = (e) => { const s = getComputedStyle(e); const b = e.getBoundingClientRect(); return s.display !== "none" && s.visibility !== "hidden" && b.width > 0 && b.height > 0; };
  const lines = [...document.querySelectorAll("[data-hairline]")].filter(vis).map((e) => { const b = e.getBoundingClientRect(); return { w: Math.round(b.width), h: Math.round(b.height), bg: getComputedStyle(e).backgroundColor, fill: getComputedStyle(e.firstElementChild).backgroundColor }; });
  const dots = [...document.querySelectorAll(".gpd, .gate [class*=dot], .pll [class*=dot], .u-set-link [class*=dot], .onb-pairw [class*=dot]")].filter(vis).length;
  const status = [...document.querySelectorAll("[role=status], [role=alert], .frf")].filter(vis).map((e) => e.textContent.trim()).filter(Boolean);
  const button = [...document.querySelectorAll(".gate button[type=submit]")].map((b) => ({ text: b.textContent.trim(), busy: b.getAttribute("aria-busy") }));
  // Every hairline drawn or not, with why not: its box, display and visibility, and its frame's.
  const hairAll = [...document.querySelectorAll("[data-hairline]")].map((e) => { const b = e.getBoundingClientRect(); const s = getComputedStyle(e); const f = e.parentElement; const fb = f.getBoundingClientRect(); return { w: Math.round(b.width), h: Math.round(b.height), d: s.display, v: s.visibility, frame: f.className, fw: Math.round(fb.width), fh: Math.round(fb.height), fd: getComputedStyle(f).display }; });
  return { lines, hairAll, dots, status, button, overflowX: document.documentElement.scrollWidth > innerWidth };
})()`;

/** One state's picture: a state that never came is noted with why, and the other pictures are still taken. */
async function attempt(name, device, mode, fn) {
  try {
    await fn();
  } catch (e) {
    const file = `${name}-${device}-${mode === "ink" ? "dark" : "light"}.png`;
    notes.push({ file, failed: String(e?.message ?? e).slice(0, 400) });
    console.log(file, "FAILED", String(e?.message ?? e).slice(0, 400));
  }
}

async function look(app, name, device, mode) {
  await wait(700);
  const file = `${name}-${device}-${mode === "ink" ? "dark" : "light"}.png`;
  await app.shot(join(out, file));
  const m = await app.run(MEASURE);
  notes.push({ file, ...m });
  console.log(file, J(m));
}

for (const [device, width, height] of DEVICES) {
  const touch = device !== "desktop";
  const app = await gate(width, height);
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: device === "phone" });
    if (touch) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
    }
    for (const mode of ["ink", "paper"]) {
      // The sign-in page asking an address that never answers (fetch stood in once the page is up).
      await attempt("signin-connecting", device, mode, async () => {
        await app.send("Page.navigate", { url: `${app.origin}/?mode=${mode}` });
        await app.until(`!!document.querySelector('.gate input')`);
        await app.run(`window.fetch = () => new Promise(() => {}), true`);
        await typeAndSubmit(app, ".gate input", TAIL);
        await app.until(`document.querySelector('.gate button[type=submit]')?.getAttribute('aria-busy') === 'true'`);
        await look(app, "signin-connecting", device, mode);
      });

      // The sign-in page on an https origin, given the hub's tailnet pairing link as a person pastes it: the
      // mixed-content fault, under the address the link named (never blank), with no pairing-link hint.
      await attempt("signin-mixed", device, mode, async () => {
        await app.send("Page.navigate", { url: `${SECURE}/?mode=${mode}` });
        await app.until(`!!document.querySelector('.gate input') && location.protocol === 'https:'`, 20_000);
        await typeAndSubmit(app, ".gate input", `http://${TAIL}/#k=${KEY}&t=pd_mixed`);
        await app.until(`/plain http/.test(document.querySelector('#si-e')?.textContent ?? '') && document.querySelector('.gate input')?.value === ${J(TAIL)} && !document.querySelector('#si-h')`);
        await look(app, "signin-mixed", device, mode);
      });

      // A pairing link opened at the tailnet address: connecting, then the wait on a signed-in device.
      await attempt("pairing-connecting", device, mode, async () => {
        await app.send("Page.navigate", { url: `${app.origin}/?mode=${mode}&stall=1#k=${KEY}&t=pd_demo` });
        await app.until(`document.querySelector('.gpw[data-pairing]')?.dataset.pairing === 'asking'`);
        await look(app, "pairing-connecting", device, mode);
      });
      await attempt("pairing-waiting", device, mode, async () => {
        await app.send("Page.navigate", { url: `${app.origin}/?mode=${mode}&waitpair=1#k=${KEY}&t=pd_demo2` });
        await app.until(`document.querySelector('.gpw[data-pairing]')?.dataset.pairing === 'waiting'`);
        await look(app, "pairing-waiting", device, mode);
      });
    }
  } finally {
    await app.close();
  }
}

// ------------------------------------------------------------------------------- signed in (Settings, Devices)

for (const [device, width, height] of DEVICES) {
  const touch = device !== "desktop";
  const app = await openApp({ width, height, rich: true, hover: !touch });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: device === "phone" });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STANDINS });
    for (const mode of ["ink", "paper"]) {
      const media = touch ? [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] : [];
      // "Pair a device" while its link is being made.
      await attempt("pair-loading", device, mode, async () => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&stallpair=1` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: media });
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "devices", path: ["pair"] } })`);
      await app.until(`!!document.querySelector('[data-pending=link]')`, 15_000);
      await look(app, "pair-loading", device, mode);
      notes.at(-1).frame = await app.run(`(() => { const b = document.querySelector('[data-pending=link]').getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; })()`);
      });

      // The setup guide's "Add your phone" (PairBox) while its link is being made: the frame the code's own size.
      await attempt("pairbox-loading", device, mode, async () => {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&stallpair=1` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        if (touch) await app.send("Emulation.setEmulatedMedia", { features: media });
        // A way that can carry a link: the relay, turned on (the demo's hub keeps its key; nothing is dialled for a link).
        await app.run(`__pill.the().send("workspace.set_connection", { relay: true }).answer.then(() => true, () => true)`);
        await wait(800);
        await app.run(`(__pill.onboarding.open("devices"), true)`);
        await app.until(`!!document.querySelector('.onb-pairw [data-pending=link]')`, 15_000);
        await look(app, "pairbox-loading", device, mode);
        notes.at(-1).frame = await app.run(`(() => { const b = document.querySelector('.onb-pairw [data-pending=link]').getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; })()`);
        await app.run(`(__pill.onboarding.close(), true)`);
        await app.run(`__pill.the().send("workspace.set_connection", { relay: false }).answer.then(() => true, () => true)`);
      });

      // Places, "Add machine" while its join command is being made.
      await attempt("join-loading", device, mode, async () => {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&stalljoin=1` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        if (touch) await app.send("Emulation.setEmulatedMedia", { features: media });
        await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ["add"] } })`);
        await app.until(`!!document.querySelector('[data-pending=join]')`, 15_000);
        await look(app, "join-loading", device, mode);
      });

      // Connections, with a way at the tailnet address (kept as typed in: its /pill.json is not on this network).
      await attempt("connections-tailnet", device, mode, async () => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: media });
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "devices", path: ["connections"] } })`);
      await app.until(`!!document.querySelector('form.dcx-add input')`, 15_000);
      await wait(300);
      const has = await app.run(`[...document.querySelectorAll('.dcx-l li')].some((li) => li.textContent.includes(${J(TAIL.split(":")[0])}))`);
      if (!has) {
        await typeAndSubmit(app, "form.dcx-add input", TAIL);
        await app.until(`[...document.querySelectorAll('form.dcx-add button')].some((b) => b.textContent.trim() === 'Add anyway') || [...document.querySelectorAll('.dcx-l li')].some((li) => li.textContent.includes('100.127'))`, 15_000);
        await app.run(`[...document.querySelectorAll('form.dcx-add button')].find((b) => b.textContent.trim() === 'Add anyway')?.click()`);
        await app.until(`[...document.querySelectorAll('.dcx-l li')].some((li) => li.textContent.includes('100.127'))`, 10_000);
      }
      await app.run(`[...document.querySelectorAll('.dcx-l li')].find((li) => li.textContent.includes('100.127'))?.scrollIntoView({ block: 'center' })`);
      const kind = await app.run(`[...document.querySelectorAll('.dcx-l li')].find((li) => li.textContent.includes('100.127'))?.textContent.trim().slice(0, 120)`);
      await look(app, "connections-tailnet", device, mode);
      notes.at(-1).row = kind;
      });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.json"), `${JSON.stringify(notes, null, 2)}\n`);
const bad = notes.filter((n) => n.failed || n.dots > 0 || n.overflowX);
console.log(`${notes.length} pictures in ${out}; ${bad.length} failed, or with a dot or overflow`);
if (bad.length) process.exitCode = 1;
