// A cloud sandbox provider set aside for the jobs that name it (`sandbox_provider_pinned_only`), in Chrome on the real
// app and a real hub: set, timed and given back on the provider's page, said on both lists of providers, and over by the
// hub's own clock; and none of it drawn on a hub that does not say it.
//
//   CHROME=… node --test test/sandbox-pinned-only-live.test.mjs   (needs pill/target/release/pill-hub and a vite build)
//   SHOTS=<folder> too: each surface pictured at the desktop, a tablet and a phone, in Ink and Paper.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const FEATURE = "sandbox_provider_pinned_only";

const PLUGIN = `#!/bin/sh
case "$1" in
  describe) printf '%s\\n' '{"api":1,"name":"Pool","secrets":[],"create":["job"],"fields":{"active_count":true,"live_sandboxes":true}}' ;;
  count) printf '%s\\n' '{"active":0}' ;;
  list) printf '%s\\n' '{"sandboxes":[],"next":null}' ;;
  *) printf '%s\\n' '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;

/** The app on a hub that says the part or (`off`) does not, with heavy-job providers of its own (`names`) beside the demo's. */
async function start({ off = false, finger = false, names = ["Jobs Cloud", "Spare Pool"], signal, ...size }) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: `sandbox_capacity_limits,${off ? "-" : ""}${FEATURE}` });
  let app;
  try {
    app = await openApp({ ...size, hover: !finger, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  const dir = mkdtempSync(join(tmpdir(), "pill-sbx-pin-"));
  const cmd = (name, args) => {
    const out = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub]).toString());
    assert.equal(out.ok, true, `${name}: ${J(out)}`);
  };
  const ws = () => {
    const out = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "workspace" }), "--data", app.hub]).toString());
    const [row] = Array.isArray(out) ? out : (out?.result ?? []);
    return row?.row ?? row;
  };
  for (const name of names) {
    const plugin = join(dir, `pill-sandbox-${name.replaceAll(" ", "-").toLowerCase()}`);
    writeFileSync(plugin, PLUGIN);
    chmodSync(plugin, 0o755);
    cmd("sandbox_provider.add", { kind: "custom", name, plugin, use_for_heavy_jobs: true });
  }
  const idOf = (name) => ws().sandbox_providers.find((p) => p.name === name).id;
  // The demo's own is named as the section is, which reads as a slip in a picture of it.
  const demo = ws().sandbox_providers.find((p) => p.name === "Cloud sandboxes");
  if (demo) cmd("sandbox_provider.update", { provider: demo.id, name: "Cloud Pool" });
  if (finger) {
    await app.send("Emulation.setDeviceMetricsOverride", { ...size, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  }
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && __pill.the().status.features?.includes('feat:${FEATURE}') === ${!off}`, 30_000);
  return {
    app,
    cmd,
    idOf,
    /** Heavy jobs go to `name` alone, or to every provider again. */
    alone: (name) => ws().sandbox_providers.forEach((p) => cmd("sandbox_provider.update", { provider: p.id, use_for_heavy_jobs: !name || p.name === name })),
    limits: (name) => ws().sandbox_jobs?.providers?.[idOf(name)] ?? {},
    close: async () => {
      await app.close();
      rmSync(dir, { recursive: true, force: true });
    },
  };
}

const settle = async (what, look, ms = 15_000) => {
  const until = Date.now() + ms;
  while (!look()) {
    assert.ok(Date.now() < until, `waited for ${what}`);
    await sleep(100);
  }
};
const open = async (app, ...path) => {
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "places"${path.length ? `, path: ${J(path)}` : ""} } }), true)`);
  await app.until("!!document.querySelector('.us-page #us-t')?.textContent", 15_000);
};
const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
/** What a row ends in, its parts a gap apart. */
const ending = (el) => `(() => { const v = (${el})?.querySelector('.us-row-v'); const parts = [...v?.querySelectorAll('.sbx-part') ?? []]; return (parts.length ? parts.map((s) => s.textContent.trim()).join(' ') : v?.textContent.trim()) ?? ''; })()`;
const lineOf = (name) => `(${row(name)}.querySelector('.us-row-s')?.textContent.trim() ?? '')`;
const RUNS_NAMED = "Runs only jobs that name this provider.";
const choose = (app, name, v) => app.run(`(() => { const s = ${row(name)}.querySelector('select'); s.value = ${J(v)}; s.dispatchEvent(new Event('input', { bubbles: true })); s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const shoot = async (app, name) => {
  if (!SHOTS) return;
  for (const mode of ["ink", "paper"]) {
    await app.run(`(() => { document.documentElement.dataset.mode = document.documentElement.dataset.ground = ${J(mode)}; document.querySelectorAll('.scr').forEach((x) => (x.dataset.mode = ${J(mode)})); return true; })()`);
    await sleep(400);
    const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    writeFileSync(join(SHOTS, `${name}-${mode}.png`), Buffer.from(data, "base64"));
  }
};

test("a provider is set aside, timed and given back on its page, and every list says so while it lasts", async (t) => {
  const s = await start({ width: 1440, height: 900, signal: t.signal });
  const { app } = s;
  try {
    const id = s.idOf("Spare Pool");
    await open(app, "sandboxes", id);
    await app.until(`!!${row("Heavy-job routing")}`, 15_000);
    assert.equal(await app.run(`!!${row("Auto-reset")}`), false, "nothing to reset while it is normal");
    assert.equal(await app.run(lineOf("Heavy-job routing")), "", "nor a line to say it takes jobs as ever");
    await choose(app, "Heavy-job routing", "pinned_only");
    await settle("set aside", () => s.limits("Spare Pool").routing === "pinned_only");
    assert.equal(s.limits("Spare Pool").pinned_until, undefined, "until turned off");
    await app.until(`${row("Auto-reset")}?.querySelector('select')?.value === '0'`, 10_000);
    // Others take the rest: nothing more to say of it, and once on the page alone.
    await app.until(`${lineOf("Heavy-job routing")} === ${J(RUNS_NAMED)}`, 10_000);
    assert.equal(await app.run(ending(row("Used by"))), "Heavy jobs");

    await choose(app, "Auto-reset", "1800");
    await settle("timed", () => typeof s.limits("Spare Pool").pinned_until === "number");
    await app.until(`${row("Auto-reset")}?.querySelector('select')?.value === 'at'`, 10_000);
    const timed = await app.run(`${row("Auto-reset")}.textContent`);
    assert.match(timed, /30 m left/, timed);
    assert.match(timed, /At (?:\d{1,2} \w{3}, )?\d\d:\d\d/, timed);
    await app.until(`document.querySelector('.us-page').textContent.includes('0 of 8, pinned only')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.us-page').textContent.split('30 m left').length - 1`), 1, "the time left is said once");
    // Its choices are the same ones as the time moves on: a menu open over them keeps its place.
    await app.run(`(window.__options = [...${row("Auto-reset")}.querySelectorAll('option')], true)`);
    await sleep(2_500);
    assert.deepEqual(await app.run(`[window.__options.length, window.__options.every((o) => o.isConnected)]`), [8, true]);

    for (const path of [["sandboxes"], []]) {
      await open(app, ...path);
      await app.until(`${ending(row("Spare Pool"))} === 'Pinned only 30 m left'`, 15_000);
      assert.match(await app.run(ending(row("Jobs Cloud"))), /^#\d Failover$/, "the other is normal, and keeps its rank");
    }

    await open(app, "sandboxes", id);
    await app.until(`!!${row("Heavy-job routing")}`, 15_000);
    await choose(app, "Heavy-job routing", "normal");
    await settle("given back", () => s.limits("Spare Pool").routing === undefined && s.limits("Spare Pool").pinned_until === undefined);
    await app.until(`!${row("Auto-reset")}`, 10_000);

    // Over by the hub's own clock, nothing pressed and no job waiting: the record says so, and so does the page.
    s.cmd("sandbox_provider.update", { provider: id, routing: "pinned_only", pinned_for_s: 4 });
    await app.until(`!!${row("Auto-reset")}`, 3_500);
    await settle("its time is up", () => s.limits("Spare Pool").routing === undefined, 15_000);
    await app.until(`!${row("Auto-reset")} && ${row("Heavy-job routing")}.querySelector('select').value === 'normal'`, 10_000);
  } finally {
    await s.close();
  }
});

test("the only provider for heavy jobs starts with an hour, and says what becomes of the rest", async (t) => {
  const s = await start({ width: 1440, height: 900, signal: t.signal });
  const { app } = s;
  try {
    const id = s.idOf("Spare Pool");
    s.alone("Spare Pool");
    await open(app, "sandboxes", id);
    await app.until(`!!${row("Heavy-job routing")}`, 15_000);
    const from = Date.now();
    await choose(app, "Heavy-job routing", "pinned_only");
    await settle("set aside", () => s.limits("Spare Pool").routing === "pinned_only");
    const until = s.limits("Spare Pool").pinned_until;
    assert.ok(until >= from + 3_590_000 && until <= Date.now() + 3_610_000, `an hour from then, in the one write: ${until - from}`);
    await app.until(`${lineOf("Heavy-job routing")} === ${J(`${RUNS_NAMED} Other heavy jobs wait.`)}`, 10_000);
    await app.until(`${row("Auto-reset")}?.querySelector('select')?.value === 'at'`, 10_000);

    await choose(app, "Auto-reset", "0");
    await settle("no end", () => s.limits("Spare Pool").pinned_until === undefined);
    assert.equal(s.limits("Spare Pool").routing, "pinned_only");
    await app.until(`${lineOf("Heavy-job routing")} === ${J(`${RUNS_NAMED} Other heavy jobs fail.`)}`, 10_000);
    assert.equal(await app.run(`(() => { const e = ${row("Auto-reset")}.querySelector('select'); return e.options[e.selectedIndex].textContent.trim(); })()`), "Never");

    // Another takes heavy jobs again: they go there.
    s.cmd("sandbox_provider.update", { provider: s.idOf("Jobs Cloud"), use_for_heavy_jobs: true });
    await app.until(`${lineOf("Heavy-job routing")} === ${J(RUNS_NAMED)}`, 10_000);
    // That one set aside too, for a while: they wait for it.
    s.cmd("sandbox_provider.update", { provider: s.idOf("Jobs Cloud"), routing: "pinned_only", pinned_for_s: 900 });
    await app.until(`${lineOf("Heavy-job routing")} === ${J(`${RUNS_NAMED} Other heavy jobs wait.`)}`, 10_000);
  } finally {
    await s.close();
  }
});

test("a hub that does not say it draws none of it, whatever its record holds", async (t) => {
  const s = await start({ off: true, width: 1440, height: 900, signal: t.signal });
  const { app } = s;
  try {
    const id = s.idOf("Spare Pool");
    s.cmd("sandbox_provider.update", { provider: id, routing: "pinned_only", pinned_for_s: 3600 });
    for (const path of [["sandboxes", id], ["sandboxes"], []]) {
      await open(app, ...path);
      await app.until(`document.querySelectorAll('.us-page .us-rows > li').length > 2`, 15_000);
      await sleep(500);
      assert.doesNotMatch(await app.run("document.querySelector('.us-page').textContent"), /pinned only|Heavy-job routing|Auto-reset/i, path.join("/"));
    }
  } finally {
    await s.close();
  }
});

// The rows as a busy workspace has them, by the providers' order (the app's own stand-in for live counts, as no test
// runs that many): the first full, a long name with threads, jobs and a queue, one quiet, one with a job.
const COUNTS = [
  { running: 8, thread_vms: 21, threads_running: 21, max: 8, queued: 3 },
  { running: 12, thread_vms: 46, threads_running: 46, max: 16, queued: 4 },
  { running: 0, max: 8, queued: 0 },
  { running: 1, max: 8, queued: 0 },
  { running: 0, max: 8, queued: 0 },
];
for (const [view, size] of Object.entries({ desktop: { width: 1440, height: 900 }, tablet: { width: 834, height: 1194, finger: true }, phone: { width: 390, height: 844, finger: true } })) {
  test(`nothing of it is cut or runs past the page: ${view}`, async (t) => {
    const LONG = "Home Sandbox Heavy 2", TIMED = "Proxmox Heavy 1", KEPT = "Jobs Cloud";
    const s = await start({ ...size, names: [LONG, TIMED, KEPT], signal: t.signal });
    const { app } = s;
    const set = (name, args) => s.cmd("sandbox_provider.update", { provider: s.idOf(name), ...args });
    const fits = async (name, at, block = "center") => {
      await app.run(`(${at}.scrollIntoView({ block: ${J(block)} }), true)`);
      await sleep(300);
      const over = await app.run(`[...document.querySelectorAll('.us-page .us-rows > li, .us-page .us-row-v, .us-page .sbx-part, .us-page .sbx-chip')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && (r.right > innerWidth + 1 || r.left < -1); }).map((e) => e.textContent.trim())`);
      assert.deepEqual(over, [], `${view}, ${name}`);
      await shoot(app, `${view}-${name}`);
    };
    try {
      // Its page: normal; then set aside, for a while.
      await open(app, "sandboxes", s.idOf(LONG));
      await app.until(`!!${row("Heavy-job routing")}`, 15_000);
      await fits("normal", row("Heavy-job routing"));
      set(LONG, { routing: "pinned_only", pinned_for_s: 1_730 });
      await app.until(`${row("Auto-reset")}?.querySelector('select')?.value === 'at'`, 15_000);
      await fits("provider", row("Heavy-job routing"));
      // As far down as its jobs: one behind another, as the first in line has no such section on a hub that limits sandboxes.
      set(TIMED, { routing: "pinned_only", pinned_for_s: 1_730 });
      await open(app, "sandboxes", s.idOf(TIMED));
      await app.until(`document.querySelector('.us-page').textContent.includes('0 of 8, pinned only')`, 15_000);
      await fits("jobs", `[...document.querySelectorAll('.us-page *')].find((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.data.includes('0 of 8, pinned only')))`);

      // The only one for heavy jobs, with no end.
      s.alone(LONG);
      set(LONG, { routing: "pinned_only", pinned_for_s: 0 });
      await open(app, "sandboxes", s.idOf(LONG));
      await app.until(`!!${row("Heavy-job routing")}`, 15_000);
      await app.until(`${lineOf("Heavy-job routing")}.endsWith('Other heavy jobs fail.')`, 15_000);
      await fits("alone", row("Heavy-job routing"));

      // The lists: a long name with a day to go and much running, one with minutes, one with no end.
      s.alone("");
      set(LONG, { routing: "pinned_only", pinned_for_s: 86_030 });
      set(TIMED, { routing: "pinned_only", pinned_for_s: 1_730 });
      set(KEPT, { routing: "pinned_only" });
      await app.run(`__pill.sandboxJobs.fixture(${J(COUNTS)}).then(() => true)`);
      for (const [name, path] of [["list", ["sandboxes"]], ["places", []]]) {
        await open(app, ...path);
        await app.until(`/^Pinned only 23 h 5\\d m left$/.test(${ending(row(LONG))}) && /^Pinned only 2\\d m left$/.test(${ending(row(TIMED))}) && ${ending(row(KEPT))} === 'Pinned only'`, 15_000);
        await app.until(`${lineOf(LONG)}.includes('46 threads')`, 15_000);
        // The time left stands beside the words on one line; on the phone under them, whatever the row's length.
        const parts = await app.run(`[${row(LONG)}, ${row(TIMED)}].map((li) => { const [a, b] = [...li.querySelectorAll('.sbx-aside > .sbx-part')].map((e) => e.getBoundingClientRect()); return { under: b.top >= a.bottom - 1, ends: Math.abs(a.right - b.right) <= 1 }; })`);
        assert.deepEqual(parts, Array(2).fill({ under: view === "phone", ends: view === "phone" }), `${view}, ${name}`);
        await fits(name, row(TIMED));
      }
    } finally {
      await s.close();
    }
  });
}
