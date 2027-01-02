// Pictures and measures of Track #9 (waves/active #45262): a machine's live telemetry on its page in the running app
// (Settings → Places → a machine), for the 4-layer UI gate's look by eye and its floors. On the desktop (1440x900, a
// mouse), a tablet (834x1194, a finger) and a phone (390x844, a finger), each in Dark and Light:
//
//   machine-live      a MacBook Pro's realistic telemetry: CPU, Memory, GPU, Disk, Network and Battery cards
//   machine-breakdown the same page at Memory by type, Memory by app and Power by app (the phone: its Memory pick)
//   machine-power     the phone only: Power picked
//   machine-high      high load (80% and past): the fault tone, mark and "High" on CPU, Memory, GPU, Disk; Battery Low
//   machine-linux     what pill-node's own collector sampled on the box this runs on (TELEMETRY_LIVE, a JSON file the
//                     ignored Rust test `dump_live_telemetry` writes): a real Linux machine, so no Battery card
//   machine-offline   an offline machine (the demo's Home server): no live usage drawn at all
//
// The demo's stand-in node is not pill-node and says no `machine_telemetry`, so the page's own hub read is stood in for
// `node.telemetry` alone (`__pill.the().read`), as files-reveal-shots does for `files.volumes`; every other read goes to
// the demo hub. Each state is held to layout-lint's own floors (AUDIT_EXPR, FLOORS_EXPR, COPY_FLOOR, GLOSSARY_FLOOR):
// only what is new against the same page with no telemetry counts. Also held: the page reads every 2.5 s while open
// and stops on leaving; no status dot, no mid-dot, no "Node"; two cards a row on the desktop and tablet, one on a phone.
//
//   CHROME=… TELEMETRY_LIVE=… node test/machine-telemetry-shots.mjs <folder>   (SHOTS_FMT=webp for a small pack)
//
// Writes the pictures, facts.json (every measure) and manifest.json (sha256 of each picture). Exits 1 on a miss.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { AUDIT_EXPR, COPY_FLOOR, FLOORS_EXPR, GLOSSARY_FLOOR } from "./layout-lint.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "machine-telemetry-shots");
mkdirSync(out, { recursive: true });
// The page is drawn where the hub offers it, whatever stage the demo's own channel is at.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "machine_resource_usage" });
const FMT = process.env.SHOTS_FMT === "webp" ? "webp" : "png";
const Q = Math.min(100, Math.max(1, Number(process.env.SHOTS_Q) || 80));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const GB = 1024 ** 3;
const MB = 1024 ** 2;
/** A minute of history: 30 points about `mid`, swinging by `swing`. */
const wave = (mid, swing, seed = 1) => Array.from({ length: 30 }, (_, i) => Math.max(0, Math.min(100, Math.round(mid + swing * Math.sin((i + seed) / 4.2) + (swing / 2) * Math.sin((i * seed) / 1.7)))));
const flow = (mid, seed) => Array.from({ length: 30 }, (_, i) => Math.max(0, Math.round(mid * (1 + 0.6 * Math.sin((i + seed) / 3.1) + 0.3 * Math.cos(i / 1.3)))));

/** A MacBook Pro (M3 Max, 64 GB) at a working afternoon's load. */
const MAC = {
  os: "macos",
  interval_ms: 2000,
  sampled_at_ms: Date.now(),
  cpu: { usage_pct: 34, user_pct: 22, system_pct: 12, cores: 16, load_1m: 4.82, history_pct: wave(31, 9, 2) },
  memory: {
    used_bytes: 41.2 * GB,
    total_bytes: 64 * GB,
    used_pct: 64.4,
    pressure: "normal",
    breakdown: [
      { label: "Active", bytes: 22.4 * GB },
      { label: "Wired", bytes: 9.1 * GB },
      { label: "Compressed", bytes: 9.7 * GB },
      { label: "Free", bytes: 22.8 * GB },
    ],
    history_pct: wave(63, 2, 5),
  },
  gpu: { name: "Apple M3 Max", usage_pct: 23, memory_used_bytes: 3.1 * GB, history_pct: wave(20, 12, 7) },
  disk: { volume_name: "Startup disk", mount_point: "/", used_bytes: 1.31 * 1024 * GB, total_bytes: 2 * 1024 * GB, used_pct: 65.5, available_bytes: 0.69 * 1024 * GB },
  network: { rx_bytes_per_sec: 2.4 * MB, tx_bytes_per_sec: 0.37 * MB, history_rx: flow(2.1 * MB, 1), history_tx: flow(0.35 * MB, 4) },
  battery: { charge_pct: 76, charging: false, power_source: "battery", time_remaining_mins: 221, health_pct: 91 },
  memory_by_app: [
    { app_name: "Google Chrome", bytes: 9.8 * GB, pct: 15.3, process_count: 23 },
    { app_name: "Visual Studio Code", bytes: 4.6 * GB, pct: 7.2, process_count: 14 },
    { app_name: "Pill", bytes: 2.9 * GB, pct: 4.5, process_count: 6 },
    { app_name: "Docker Desktop", bytes: 2.4 * GB, pct: 3.8, process_count: 9 },
    { app_name: "Slack", bytes: 1.7 * GB, pct: 2.7, process_count: 6 },
    { app_name: "Figma", bytes: 1.5 * GB, pct: 2.3, process_count: 5 },
    { app_name: "WindowServer", bytes: 1.1 * GB, pct: 1.7, process_count: 1 },
    { app_name: "WebKit", bytes: 0.9 * GB, pct: 1.4, process_count: 7 },
  ],
  power_by_app: [
    { app_name: "Visual Studio Code", cpu_pct: 46.2, energy_score: 38.5, process_count: 14 },
    { app_name: "Google Chrome", cpu_pct: 31.4, energy_score: 27.9, process_count: 23 },
    { app_name: "Docker Desktop", cpu_pct: 18.0, energy_score: 16.2, process_count: 9 },
    { app_name: "WindowServer", cpu_pct: 9.4, energy_score: 8.8, process_count: 1 },
    { app_name: "Figma", cpu_pct: 7.2, energy_score: 5.6, process_count: 5 },
    { app_name: "pill-node", cpu_pct: 6.1, energy_score: 4.8, process_count: 1 },
    { app_name: "Slack", cpu_pct: 1.2, energy_score: 2.4, process_count: 6 },
    { app_name: "Spotify", cpu_pct: 0.8, energy_score: 1.1, process_count: 4 },
  ],
};
/** The same Mac under a full build and a render: past 80% on CPU, Memory, GPU and Disk; its battery low. */
const HIGH = {
  ...MAC,
  cpu: { usage_pct: 91, user_pct: 63, system_pct: 28, cores: 16, load_1m: 18.4, history_pct: wave(84, 9, 3) },
  memory: { ...MAC.memory, used_bytes: 55.9 * GB, used_pct: 87.3, pressure: "warning", breakdown: [{ label: "Active", bytes: 31.2 * GB }, { label: "Wired", bytes: 11.4 * GB }, { label: "Compressed", bytes: 13.3 * GB }, { label: "Free", bytes: 8.1 * GB }], history_pct: wave(85, 3, 6) },
  gpu: { ...MAC.gpu, usage_pct: 84, memory_used_bytes: 11.6 * GB, history_pct: wave(80, 10, 8) },
  disk: { ...MAC.disk, used_bytes: 1.72 * 1024 * GB, used_pct: 86.0, available_bytes: 0.28 * 1024 * GB },
  battery: { charge_pct: 14, charging: false, power_source: "battery", time_remaining_mins: 38, health_pct: 91 },
  power_by_app: [
    { app_name: "cargo", cpu_pct: 612.4, energy_score: 548.0, process_count: 17 },
    { app_name: "Final Cut Pro", cpu_pct: 188.2, energy_score: 171.3, process_count: 4 },
    ...MAC.power_by_app.slice(0, 6),
  ],
};
const LIVE = process.env.TELEMETRY_LIVE && existsSync(process.env.TELEMETRY_LIVE) ? JSON.parse(readFileSync(process.env.TELEMETRY_LIVE, "utf8")) : null;

const facts = [];
const misses = [];
const shots = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}
async function shoot(app, name) {
  await wait(500);
  const { data } = await app.send("Page.captureScreenshot", { format: FMT, ...(FMT === "webp" ? { quality: Q } : {}), captureBeyondViewport: false });
  const bytes = Buffer.from(data, "base64");
  writeFileSync(join(out, `${name}.${FMT}`), bytes);
  shots.push({ name: `${name}.${FMT}`, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") });
  console.log(`shot ${name}.${FMT} ${bytes.length} B`);
}
async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${name}: did not draw (${String(e.message).slice(0, 300)})`);
    console.log(`MISS ${name}: did not draw: ${String(e.message).slice(0, 300)}`);
  }
}

const TITLE = `(document.querySelector('.us-page #us-t')?.textContent ?? '')`;
/** Scrolls the page and every scroller holding it back to the top: its title and lead in view. */
const TOP = `(() => { for (let e = document.querySelector('.us-page .us-col'); e; e = e.parentElement) { if (e.scrollHeight > e.clientHeight + 1) e.scrollTop = 0; } window.scrollTo(0, 0); return true; })()`;
const sec = (name) => `document.querySelector(${J(`.us-page section[data-sec-name="${name}"]`)})`;
async function openPlaces(app, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places"${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}

/** `node.telemetry` stood in on the page: what `window.__mtl` names, counted; every other read goes to the demo hub. */
const STAND_IN = `(() => {
  const P = __pill.the();
  if (!P.__realRead) P.__realRead = P.read.bind(P);
  window.__mtlReads = window.__mtlReads || 0;
  P.read = (name, args) => {
    if (name !== 'node.telemetry') return P.__realRead(name, args);
    window.__mtlReads++;
    const said = window.__mtlData?.[window.__mtl];
    return Promise.resolve(said ? { ...said, node: args.node, available: true, sampled_at_ms: Date.now() } : { node: args.node, available: false, why: 'update_needed' });
  };
  return true;
})()`;
const setData = (app, mode) => app.run(`(window.__mtlData = ${J({ mac: MAC, high: HIGH, ...(LIVE ? { linux: LIVE } : {}) })}, window.__mtl = ${J(mode)}, true)`);

/** The findings layout-lint's own floors make of the page as it is drawn now, as words. */
async function floors(app, finger) {
  const audit = (await app.run(AUDIT_EXPR)) ?? [];
  const fl = (await app.run(FLOORS_EXPR(finger)))?.issues ?? [];
  const copy = (await app.run(COPY_FLOOR)) ?? [];
  const glossary = (await app.run(GLOSSARY_FLOOR)) ?? [];
  const words = (x) => (typeof x === "string" ? x : `${x.rule}: ${x.detail}`).replace(/ at -?\d+,-?\d+/, "");
  return new Set([...audit, ...fl, ...copy, ...glossary].map(words));
}

const MTL = `document.querySelector('.mtl')`;
const MEASURE = `(() => {
  const m = ${MTL};
  if (!m) return null;
  const grid = m.querySelector('.mtl-grid');
  const cards = [...m.querySelectorAll('.mtl-card')].map((c) => ({ metric: c.dataset.metric, flag: c.dataset.flag ?? null, name: c.querySelector('.mtl-n')?.textContent, fig: c.querySelector('.mtl-v')?.textContent + c.querySelector('.mtl-u')?.textContent, facts: c.querySelectorAll('.mtl-kv > div').length, mark: !!c.querySelector('.mtl-flag svg use[href="#i-fault"]'), flagWord: c.querySelector('.mtl-flag')?.textContent.trim() ?? null, figColor: getComputedStyle(c.querySelector('.mtl-v')).color }));
  const probe = document.createElement('span'); probe.style.color = 'var(--u-fault)'; m.appendChild(probe); const fault = getComputedStyle(probe).color; probe.remove();
  const text = m.innerText;
  // Small filled rounds anywhere in it (layout-lint's own rule, here on its part alone).
  const dots = [...m.querySelectorAll('*')].filter((el) => { if (el instanceof SVGElement) return false; const r = el.getBoundingClientRect(); if (r.width < 3 || r.width > 16 || Math.abs(r.width - r.height) > 2 || (el.textContent || '').trim()) return false; const s = getComputedStyle(el); return (parseFloat(s.borderTopLeftRadius) || 0) >= r.width / 2 - 1.5 && !/rgba\\(0, 0, 0, 0\\)|transparent/.test(s.backgroundColor); }).map((el) => el.className);
  const vw = document.documentElement.clientWidth;
  const past = [...m.querySelectorAll('*')].filter((el) => { const r = el.getBoundingClientRect(); return r.width > 1 && (r.right > vw + 0.5 || r.left < -0.5); }).length;
  // Cut words: a fact, a card's name or an app's name drawn with an ellipsis.
  const cut = [...m.querySelectorAll('.mtl-kv dt, .mtl-kv dd, .mtl-n')].filter((el) => el.getClientRects().length && el.scrollWidth > el.clientWidth + 1).map((el) => el.textContent.trim());
  const heads = [...m.querySelectorAll('.mtl-apps .mtl-ah > span')].filter((el) => el.getClientRects().length && getComputedStyle(el).display !== 'none').map((el) => el.textContent.trim());
  return { cut, heads, cols: getComputedStyle(grid).gridTemplateColumns.split(' ').length, cards, fault, midDot: /\\u00b7/.test(text), node: /\\bNodes?\\b/.test(text), dots, past, secs: [...m.querySelectorAll('section.us-sec')].map((s) => s.dataset.secName), apps: [...m.querySelectorAll('.mtl-app')].length, pick: [...m.querySelectorAll('.mtl-seg-pick [data-slot=segmented-control-item]')].map((b) => Math.round(b.getBoundingClientRect().height)) };
})()`;

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, scale: 1, rich: true });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    }
    const nodes = rows(app.hub, "node");
    const studio = nodes.find((n) => n.name === "Studio server");
    const home = nodes.find((n) => n.name === "Home server");
    hold(`${view}`, "the demo's machines", !!studio && !!home, nodes.map((n) => n.name));
    for (const m of ["ink", "paper"]) {
      const mode = m === "ink" ? "dark" : "light";
      const tag = (s) => `${s}-${view}-${mode}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(m)} && !!document.querySelector('.col, .main')`, 30_000);
      await wait(400);
      await app.run(STAND_IN);
      hold(tag("view"), "pointer", (await app.run(`matchMedia('(pointer: coarse)').matches`)) === finger, finger);

      const NONE = `(document.querySelector('.us-page .us-col > .us-none')?.textContent ?? '')`;
      const LEAD = `(document.querySelector('.us-page .us-col > .us-lead')?.textContent ?? '')`;
      // The machine's own page: compact, a Resource usage row in its Machine section, no cards, and no read at all.
      await attempt(tag("machine-page"), async () => {
        await setData(app, "mac");
        await openPlaces(app, studio.id);
        await app.until(`${TITLE} === 'Studio server' && !!${sec("Machine")}`, 15_000);
        const before = await app.run(`window.__mtlReads`);
        await wait(3200);
        const after = await app.run(`window.__mtlReads`);
        const page = await app.run(`({ mtl: !!${MTL}, row: [...${sec("Machine")}.querySelectorAll('.us-rows > li')].map((li) => li.querySelector('.us-row-n')?.textContent.trim()).includes('Resource usage'), opens: !!${sec("Machine")}.querySelector('[data-detail-key="resource-usage"], button.us-row') })`);
        hold(tag("machine-page"), "a Resource usage row in Machine, no cards on the machine's page", page.row && !page.mtl, page);
        hold(tag("machine-page"), "the machine's page reads no telemetry", after === before, after - before);
        await app.run(TOP);
        await shoot(app, tag("machine-page"));
      });

      // Its Resource usage page for a machine that cannot answer: one short state, and what the floors find there is
      // not this change's.
      await setData(app, "none");
      await openPlaces(app);
      await openPlaces(app, studio.id, "resource-usage");
      await app.until(`${TITLE} === 'Resource usage'`, 15_000);
      await wait(800);
      const baseline = await app.run(`({ mtl: !!${MTL}, none: ${NONE}, lead: ${LEAD} })`);
      hold(tag("baseline"), "a machine from before telemetry: Update required, under On <machine>", !baseline.mtl && baseline.none === "Update required" && baseline.lead === "On Studio server", baseline);
      const base = await floors(app, finger);

      const state = async (name, data, check) =>
        attempt(tag(name), async () => {
          await setData(app, data);
          await openPlaces(app);
          await openPlaces(app, studio.id, "resource-usage");
          await app.until(`${TITLE} === 'Resource usage' && !!${MTL}?.querySelector('.mtl-card')`, 15_000);
          await wait(300);
          const got = await app.run(MEASURE);
          hold(tag(name), "two cards a row on the desktop and tablet, one on a phone", got.cols === (view === "phone" ? 1 : 2), got.cols);
          hold(tag(name), "no status dot, no mid-dot, no Node", !got.dots.length && !got.midDot && !got.node, { dots: got.dots, midDot: got.midDot, node: got.node });
          hold(tag(name), "nothing past the screen's edges", got.past === 0, got.past);
          hold(tag(name), "no card fact or card name cut with an ellipsis", !got.cut.length, got.cut);
          hold(tag(name), "three facts a card at most, at least one", got.cards.every((c) => c.facts >= 1 && c.facts <= 3), got.cards.map((c) => [c.metric, c.facts]));
          const now = await floors(app, finger);
          const fresh = [...now].filter((x) => !base.has(x));
          hold(tag(name), "layout-lint's floors find nothing new", !fresh.length, fresh.slice(0, 8));
          await check(got);
          // From the top: the page's title (Resource usage) and its lead (On <machine>) above the cards.
          await app.run(TOP);
          await shoot(app, tag(`machine-${name}`));
        });

      await state("live", "mac", async (got) => {
        hold(tag("live"), "every part a Mac says has its card, in order", J(got.cards.map((c) => c.metric)) === J(["cpu", "memory", "gpu", "disk", "network", "battery"]), got.cards.map((c) => c.metric));
        hold(tag("live"), "no high load drawn at a normal load", got.cards.every((c) => !c.flag), got.cards.map((c) => c.flag));
        hold(tag("live"), "its sections", J(got.secs) === J(view === "phone" ? ["Memory by type", "By app"] : ["Memory by type", "Memory by app", "Power by app"]), got.secs);
        if (view === "phone") hold(tag("live"), "Memory and Power take a finger (44px)", got.pick.length === 2 && got.pick.every((h) => h >= 44), got.pick);
      });

      await attempt(tag("breakdown"), async () => {
        await app.run(`document.querySelector('.mtl section[data-mtl="types"]').scrollIntoView({ block: 'start' }), true`);
        const types = await app.run(`[...document.querySelectorAll('.mtl-legend > li')].map((li) => li.querySelector('.mtl-lk').textContent)`);
        hold(tag("breakdown"), "Memory by type: Active, Wired, Compressed, Free", J(types) === J(["Active", "Wired", "Compressed", "Free"]), types);
        const apps = await app.run(`[...document.querySelectorAll('.mtl-apps[data-kind=memory] .mtl-app')].map((li) => [li.querySelector('.mtl-an').textContent, li.querySelector('.mtl-pc').textContent])`);
        hold(tag("breakdown"), "Memory by app: folded apps with their processes", apps[0]?.[0] === "Google Chrome" && apps[0]?.[1] === "23 procs" && apps.length === 8, apps.slice(0, 3));
        await shoot(app, tag("machine-breakdown"));
        if (view === "phone") {
          await app.run(`[...document.querySelectorAll('.mtl-seg-pick [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Power').click(), true`);
          await app.until(`!!document.querySelector('.mtl-apps[data-kind=power]')`, 5_000);
          const power = await app.run(`[...document.querySelectorAll('.mtl-apps[data-kind=power] .mtl-app .mtl-an')].map((n) => n.textContent)`);
          hold(tag("power"), "Power picked: the apps by power", power[0] === "Visual Studio Code" && power.length === 8, power.slice(0, 3));
          const heads = (await app.run(MEASURE)).heads;
          hold(tag("power"), "its two figures named: App, CPU, 1 min", JSON.stringify(heads) === JSON.stringify(["App", "CPU", "1 min"]), heads);
          await app.run(`document.querySelector('.mtl section[data-mtl="apps"]').scrollIntoView({ block: 'start' }), true`);
          await shoot(app, tag("machine-power"));
        } else {
          await app.run(`document.querySelector('.mtl section[data-mtl="power"]').scrollIntoView({ block: 'end' }), true`);
          const power = await app.run(`[...document.querySelectorAll('.mtl-apps[data-kind=power] .mtl-app .mtl-an')].map((n) => n.textContent)`);
          hold(tag("breakdown"), "Power by app beside", power[0] === "Visual Studio Code", power.slice(0, 3));
        }
      });

      await state("high", "high", async (got) => {
        const flagged = got.cards.filter((c) => c.flag === "high").map((c) => c.metric);
        hold(tag("high"), "CPU, Memory, GPU and Disk read High", J(flagged) === J(["cpu", "memory", "gpu", "disk"]), flagged);
        const marked = got.cards.filter((c) => c.flag);
        hold(tag("high"), "each with the fault mark and its word, never a dot", marked.every((c) => c.mark && /^(High|Low)$/.test(c.flagWord)), marked.map((c) => [c.metric, c.mark, c.flagWord]));
        hold(tag("high"), "the figure in the fault tone", marked.every((c) => c.figColor === got.fault), marked.map((c) => c.figColor).concat(got.fault));
        hold(tag("high"), "Battery reads Low", got.cards.find((c) => c.metric === "battery")?.flag === "low", got.cards.find((c) => c.metric === "battery"));
      });

      if (LIVE)
        await state("linux", "linux", async (got) => {
          const said = ["cpu", "memory", "gpu", "disk", "network", "battery"].filter((k) => LIVE[k]);
          hold(tag("linux"), "the box's own parts, and only those (no battery on a server)", J(got.cards.map((c) => c.metric)) === J(said), { drawn: got.cards.map((c) => c.metric), said });
          hold(tag("linux"), "its own apps, folded", got.apps > 0, got.apps);
        });
      else hold(tag("linux"), "TELEMETRY_LIVE names pill-node's own sample", false, process.env.TELEMETRY_LIVE ?? null);

      await attempt(tag("offline"), async () => {
        await setData(app, "mac");
        await openPlaces(app, home.id);
        await app.until(`${TITLE} === 'Home server' && !!${sec("Machine")}`, 15_000);
        const row = await app.run(`[...${sec("Machine")}.querySelectorAll('.us-rows > li')].map((li) => [li.querySelector('.us-row-n')?.textContent.trim(), li.querySelector('.us-row-v')?.textContent.trim()]).find(([n]) => n === 'Resource usage')?.[1] ?? null`);
        hold(tag("offline"), "an offline machine's Resource usage row says Offline", row === "Offline", row);
        const reads = await app.run(`window.__mtlReads`);
        await openPlaces(app, home.id, "resource-usage");
        await app.until(`${TITLE} === 'Resource usage'`, 15_000);
        await wait(3000);
        const shown = await app.run(`({ mtl: !!${MTL}, none: ${NONE}, lead: ${LEAD}, reads: window.__mtlReads - ${reads} })`);
        hold(tag("offline"), "its page: Offline, no cards, no read", !shown.mtl && shown.none === "Offline" && shown.lead === "On Home server" && shown.reads === 0, shown);
        await shoot(app, tag("machine-offline"));
      });

      // Read every 2.5 s while open; nothing once it is left.
      if (m === "ink")
        await attempt(tag("polling"), async () => {
          await setData(app, "mac");
          await openPlaces(app, studio.id, "resource-usage");
          await app.until(`!!${MTL}`, 15_000);
          const a = await app.run(`window.__mtlReads`);
          await wait(5600);
          const b = await app.run(`window.__mtlReads`);
          hold(tag("polling"), "read about every 2.5 s while open", b - a >= 2 && b - a <= 3, b - a);
          await openPlaces(app);
          await wait(300);
          const c = await app.run(`window.__mtlReads`);
          await wait(5600);
          const d = await app.run(`window.__mtlReads`);
          hold(tag("polling"), "no read once the page is left", d === c, d - c);
        });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "facts.json"), J(facts, null, 2));
writeFileSync(join(out, "manifest.json"), J({ shots, misses }, null, 2));
console.log(`\n${shots.length} pictures, ${facts.length} measures, ${misses.length} missed`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length ? 1 : 0);
