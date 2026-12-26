// Cloud sandboxes on a hub that limits them (`sandbox_capacity_limits`), in Chrome on the real app: providers put in
// order by a mouse, a finger and the keyboard on both lists; Capacity, for all of them and one; and a thread that finds
// no room waiting as one does for a machine, in its thread and in the Queue. The wait is a real one: a provider whose
// `create` never answers holds the one sandbox allowed.
//
//   CHROME=… node --test test/sandbox-capacity-live.test.mjs   (needs pill/target/release/pill-hub and a vite build)
//   SHOTS=<folder> too: each surface pictured at the desktop, a tablet and a phone, in Ink and Paper. Run it on a host
//   whose /etc/hostname is a container's (`3f2a9c1b7d04`), so the hub reads "Pill hub", never a build machine's address.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const ok = (hub, name, args) => {
  const out = cmd(hub, name, args);
  assert.equal(out.ok, true, `${name}: ${J(out)}`);
  return out;
};
const asThread = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub, "--as-thread-id", thread]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rowsOf = (hub, kind) => {
  const out = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(out) ? out : (out?.result ?? [])).map((r) => r?.row ?? r);
};
const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? null;

// A provider whose sandboxes take threads and are never done being made.
const PLUGIN = `#!/bin/sh
case "$1" in
  describe) printf '%s\\n' '{"api":1,"name":"Pool","secrets":[],"create":["project","ttl","from","inbound","isolated"],"fields":{"active_count":true,"live_sandboxes":true,"stop_action":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
  count) printf '%s\\n' '{"active":0}' ;;
  list) printf '%s\\n' '{"sandboxes":[],"next":null}' ;;
  create) sleep 900 ;;
  *) printf '%s\\n' '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;

/**
 * The app on a hub that says the part, with three providers of its own beside the demo's; at a desk with a mouse, or
 * (`finger`) on a touch screen.
 */
async function start({ finger = false, signal, ...size }) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "sandbox_capacity_limits" });
  let app;
  try {
    app = await openApp({ ...size, hover: !finger, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  const dir = mkdtempSync(join(tmpdir(), "pill-sbx-cap-"));
  for (const name of ["Home Sandbox", "Jobs Cloud", "Spare Pool"]) {
    const plugin = join(dir, `pill-sandbox-${name.split(" ")[0].toLowerCase()}`);
    writeFileSync(plugin, PLUGIN);
    chmodSync(plugin, 0o755);
    ok(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin, use_for_heavy_jobs: name !== "Home Sandbox" });
  }
  const ws = () => rowsOf(app.hub, "workspace")[0];
  // The demo's own is named as the section is, which reads as a slip in a picture of it.
  const demo = ws().sandbox_providers.find((p) => p.name === "Cloud sandboxes");
  if (demo) ok(app.hub, "sandbox_provider.update", { provider: demo.id, name: "Cloud Pool" });
  if (finger) {
    await app.send("Emulation.setDeviceMetricsOverride", { ...size, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  }
  assert.equal(await app.run("matchMedia('(any-hover: hover)').matches"), !finger, finger ? "a finger hovers nothing" : "a mouse at the desk");
  await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && __pill.the().status.features?.includes('feat:sandbox_capacity_limits') === true", 30_000);
  return {
    app,
    ws,
    names: () => ws().sandbox_providers.map((p) => p.name),
    idOf: (name) => ws().sandbox_providers.find((p) => p.name === name).id,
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
async function open(app, ...path) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "places"${path.length ? `, path: ${J(path)}` : ""} } }), true)`);
  await app.until("!!document.querySelector('.us-page #us-t')?.textContent", 15_000);
}
/** The rows put in order where they stay: their words are all in, so none grows a line and moves the rest. */
const rowsStill = async (app) => {
  const where = () => app.run(`JSON.stringify([...document.querySelectorAll('.us-page li[data-provider]')].map((li) => { const r = li.getBoundingClientRect(); return [r.top, r.height]; }))`);
  for (let was = await where(), same = 0, n = 0; same < 5; n++) {
    assert.ok(n < 100, `the rows never lie still: ${was}`);
    await sleep(100);
    const now = await where();
    same = now === was ? same + 1 : 0;
    was = now;
  }
};
const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const grip = (name) => `${row(name)}?.querySelector(':scope > .us-grip')`;
const ends = `[...document.querySelectorAll('.us-page li[data-provider]')].map((li) => li.querySelector('.us-row-v')?.textContent.trim() ?? '')`;
const listed = `[...document.querySelectorAll('.us-page li[data-provider] .us-row-n')].map((n) => n.textContent.trim())`;
const middle = (app, el) => app.run(`(() => { const e = ${el}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
const at = (app, el) => app.run(`(() => { const r = (${el}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, top: r.top, bottom: r.bottom }; })()`);
const mouse = (app, type, p, buttons = 1) => app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", buttons, clickCount: 1 });
const flip = (app, name) => app.run(`(${row(name)}.querySelector('[role=switch]').click(), true)`);
const type = (app, name, v) => app.run(`(() => { const i = ${row(name)}.querySelector('input.us-step-n'); i.focus(); i.value = ${J(v)}; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const shot = async (app, name) => {
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
};
/** The page as it stands, in Ink and in Paper. */
const shoot = async (app, view, name) => {
  if (!SHOTS) return;
  for (const mode of ["ink", "paper"]) {
    await inMode(app, mode);
    await shot(app, `${view}-${mode}-${name}`);
  }
};
const inMode = async (app, mode) => {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(mode)}; document.querySelectorAll('.scr').forEach((x) => (x.dataset.mode = ${J(mode)})); return true; })()`);
  await sleep(400);
};
const RANKS = ["#1 Primary", "#2 Failover", "#3 Failover", "#4 Failover"];
/** A row is held: once the others have stepped aside, the ranks read in order down the page and no row covers another. */
async function parted(app) {
  await sleep(300);
  const rows = await app.run(`[...document.querySelectorAll('.us-page li[data-provider]')].map((li) => { const r = li.getBoundingClientRect(); return { rank: li.querySelector('.us-row-v')?.textContent.trim(), top: r.top, bottom: r.bottom, held: li.classList.contains('sbx-held') }; }).sort((a, b) => a.top - b.top)`);
  assert.deepEqual(rows.map((r) => r.rank), RANKS, J(rows));
  assert.equal(rows.filter((r) => r.held).length, 1);
  for (let i = 1; i < rows.length; i++) {
    const [over, under] = [rows[i - 1], rows[i]];
    assert.ok(over.bottom - under.top <= Math.min(over.bottom - over.top, under.bottom - under.top) / 2 + 1, `${over.rank} covers ${under.rank}: ${J(rows)}`);
  }
}
/** How a provider's grip is drawn, to a tenth of a pixel: its target, its fill, and where the dots and the name stand by that. */
const drawn = (app, name) =>
  app.run(`(() => {
    const g = ${grip(name)}, dots = g.querySelector('.u-ic').getBoundingClientRect(), box = g.getBoundingClientRect(), css = getComputedStyle(g), fill = getComputedStyle(g, '::before');
    const n = (v) => Math.round(v * 10) / 10 || 0, w = parseFloat(fill.width), h = parseFloat(fill.height);
    // The fill stands in the middle of the grip's one cell, inside its padding.
    const from = (box.left + parseFloat(css.paddingLeft) + box.right - parseFloat(css.paddingRight) - w) / 2;
    return { target: [n(box.width), n(box.height)], width: fill.width, height: fill.height, color: fill.backgroundColor, own: css.backgroundColor, off: n(dots.left + dots.width / 2 - (from + w / 2)), offY: n(dots.top + dots.height / 2 - (box.top + box.height / 2)), gap: n(${row(name)}.querySelector('.us-row-n').getBoundingClientRect().left - (from + w)) };
  })()`);
const CLEAR = /^(rgba\(0, 0, 0, 0\)|transparent)$/;
/** The design's own measures: the same fill at each size, inside a finger's target. */
const GRIP = {
  desktop: { target: [24, 32], gap: 7 },
  tablet: { target: [44, 44], gap: 7 },
  phone: { target: [44, 44], gap: 10 },
};
const chips = `[...document.querySelectorAll('.sbxcap-adv > button .sbx-chip')].map((c) => [...c.querySelectorAll('span:not(.u-sr)')].map((s) => s.textContent.trim()).join(' '))`;

test("providers are put in order by a mouse and the keyboard, on both lists, and a press on a row still opens it", async (t) => {
  const s = await start({ width: 1440, height: 900, signal: t.signal });
  const { app, names } = s;
  try {
    const first = names();
    for (const path of [["sandboxes"], []]) {
      await open(app, ...path);
      await app.until(`${listed}.length === 4`, 20_000);
      const now = names();
      const last = now[3];
      const from = await middle(app, grip(last));
      const over = await at(app, row(now[0]));
      await mouse(app, "mousePressed", from);
      await mouse(app, "mouseMoved", { x: from.x, y: from.y - 20 });
      await mouse(app, "mouseMoved", { x: from.x, y: over.top - 6 });
      // Held at the top: every row says where it would stand, and stands there; nothing written yet.
      await app.until(`${ends}[3] === '#1 Primary' && ${ends}[0] === '#2 Failover'`, 5_000);
      assert.equal(await app.run(`${row(last)}.classList.contains('sbx-held')`), true);
      await parted(app);
      assert.deepEqual(names(), now);
      // Escape puts it back.
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`!document.querySelector('.sbx-held')`, 5_000);
      await mouse(app, "mouseReleased", { x: from.x, y: over.top - 6 }, 0);
      await sleep(300);
      assert.deepEqual(names(), now, "Escape moves nothing, and stays on the page");
      assert.equal(await app.run("!!document.querySelector('.us-page')"), true);

      await mouse(app, "mousePressed", from);
      await mouse(app, "mouseMoved", { x: from.x, y: from.y - 20 });
      await mouse(app, "mouseMoved", { x: from.x, y: over.top - 6 });
      await mouse(app, "mouseReleased", { x: from.x, y: over.top - 6 }, 0);
      const want = [last, ...now.slice(0, 3)];
      await app.until(`JSON.stringify(${listed}) === ${J(J(want))}`, 5_000);
      await settle("the order kept", () => J(names()) === J(want));

      // The keyboard: down one, then up with Alt; the focus stays on the grip it moved.
      const key = (k, modifiers = 0) => app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k, modifiers });
      await app.run(`(${grip(last)}.focus(), true)`);
      await key("ArrowDown");
      await settle("moved down", () => names()[1] === last);
      await app.until(`document.activeElement === ${grip(last)}`, 5_000);
      assert.match(await app.run("document.querySelector('[data-announcer=polite]').textContent"), new RegExp(`${last}, #2 Failover`));
      // Another write to the workspace, drawn: the grip is the same one, the focus still on it.
      await app.run(`(window.__grip = document.activeElement, true)`);
      const tag = `Focus ${path.length}`;
      const other = names().find((n) => n !== last);
      ok(app.hub, "sandbox_provider.update", { provider: s.idOf(other), name: tag });
      await app.until(`${listed}.includes(${J(tag)})`, 10_000);
      assert.equal(await app.run(`document.activeElement === window.__grip && window.__grip === ${grip(last)}`), true, "never made again under the keyboard");
      await key("ArrowUp", 1);
      await settle("moved up", () => names()[0] === last);
      ok(app.hub, "sandbox_provider.update", { provider: s.idOf(tag), name: other });
      await app.until(`${listed}.includes(${J(other)})`, 10_000);
    }
    assert.notDeepEqual(names(), first);
    // A press on a row's words opens its page; Priority there says the same order, and moves it.
    await open(app, "sandboxes");
    await app.until(`${listed}.length === 4`, 20_000);
    const second = names()[1];
    await app.run(`(${row(second)}.querySelector('button.us-row').click(), true)`);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(second)}`, 10_000);
    assert.equal(await app.run(`${row("Priority")}.querySelector('select').value`), "1");
  } finally {
    await s.close();
  }
});

test("a drop, Escape and the arrow keys glide the rows to where they stand, over 220 ms", async (t) => {
  const s = await start({ width: 1440, height: 900, signal: t.signal });
  const { app, names } = s;
  try {
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "no-preference" }] });
    // The app moves nothing under a test unless told to.
    assert.equal(await app.run("(globalThis.__PILL_MOTION__ = true, matchMedia('(prefers-reduced-motion: reduce)').matches)"), false);
    await open(app, "sandboxes");
    await app.until(`${listed}.length === 4`, 20_000);
    // Each glide as the browser is asked for it, and each frame drawn while one runs: where the rows stand, and which is
    // still lifted.
    await app.run(`(() => {
      const li = 'li[data-provider]', name = (e) => e.querySelector('.us-row-n')?.textContent.trim();
      window.__glides = []; window.__frames = [];
      const real = Element.prototype.animate;
      Element.prototype.animate = function (frames, how) {
        const a = real.call(this, frames, how);
        if (this.matches(li)) {
          const g = { row: name(this), from: frames[0].transform, to: frames[1].transform, duration: how.duration, easing: how.easing, began: performance.now(), ended: null };
          window.__glides.push(g);
          a.finished.then(() => (g.ended = performance.now()), () => {});
          if (window.__glides.length === 1) requestAnimationFrame(function look() {
            const rows = [...document.querySelectorAll('.us-page ' + li)];
            if (!rows.some((x) => x.getAnimations().some((y) => y.effect.getKeyframes().some((k) => k.transform && k.transform !== 'none')))) return;
            window.__frames.push(rows.map((x) => { const r = x.getBoundingClientRect(); return { row: name(x), top: r.top, bottom: r.bottom, settling: 'settling' in x.dataset }; }));
            requestAnimationFrame(look);
          });
        }
        return a;
      };
      return true;
    })()`);
    const now = names();
    const last = now[3];
    const glided = async (what, order) => {
      await app.until("window.__glides.length > 0 && window.__glides.every((g) => g.ended !== null)", 5_000);
      await sleep(60);
      const { glides, frames } = await app.run("(() => { const got = { glides: window.__glides, frames: window.__frames }; window.__glides = []; window.__frames = []; return got; })()");
      for (const g of glides) {
        assert.equal(g.duration, 220, J(g));
        assert.match(g.from, /^translateY\(-?[\d.]+px\)$/);
        assert.equal(g.to, "none");
        assert.ok(g.ended - g.began >= 200 && g.ended - g.began < 1_000, `${what}: ran ${g.ended - g.began} ms`);
      }
      assert.ok(glides.some((g) => g.row === last), `${what}: the row moved glides`);
      assert.ok(frames.length >= 3, `${what}: drawn on the way, ${frames.length} frames`);
      // The row moved is drawn over the rest until it lies still; no two of the rest ever cover each other.
      assert.ok(frames.slice(0, -1).every((f) => J(f.filter((r) => r.settling).map((r) => r.row)) === J([last])), `${what}: ${J(frames[0])}`);
      for (const f of frames) {
        const rest = f.filter((r) => !r.settling).sort((a, b) => a.top - b.top);
        for (let i = 1; i < rest.length; i++) assert.ok(rest[i].top >= rest[i - 1].bottom - 1, `${what}: ${J(f)}`);
      }
      const end = await app.run(`[...document.querySelectorAll('.us-page li[data-provider]')].map((li) => { const r = li.getBoundingClientRect(); return { row: li.querySelector('.us-row-n').textContent.trim(), rank: li.querySelector('.us-row-v')?.textContent.trim(), top: r.top, bottom: r.bottom, transform: getComputedStyle(li).transform, style: li.style.transform, settling: 'settling' in li.dataset }; })`);
      assert.deepEqual(end.map((r) => [r.row, r.rank, r.transform, r.style, r.settling]), order.map((n, i) => [n, RANKS[i], "none", "", false]), what);
      for (let i = 1; i < end.length; i++) assert.ok(end[i].top >= end[i - 1].bottom - 1, `${what}: ${J(end)}`);
      console.log(`glide ${what}: ${J(glides.map((g) => ({ row: g.row, from: g.from, ms: g.duration, ran: Math.round(g.ended - g.began), easing: g.easing })))} over ${frames.length} frames`);
    };
    const lift = async () => {
      const from = await middle(app, grip(last));
      // Let go a little under the first place, so it has some way to go still.
      const y = (await at(app, row(now[0]))).y + 12;
      await mouse(app, "mousePressed", from);
      await mouse(app, "mouseMoved", { x: from.x, y: from.y - 20 });
      await mouse(app, "mouseMoved", { x: from.x, y });
      await app.until(`${row(last)}.classList.contains('sbx-held') && ${row(last)}.querySelector('.us-row-v')?.textContent.trim() === '#1 Primary'`, 5_000);
      // The others have stepped aside before it is let go.
      await sleep(400);
      return { x: from.x, y };
    };
    const key = (k) => app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k, windowsVirtualKeyCode: { Escape: 27, ArrowUp: 38, ArrowDown: 40 }[k] });
    let held = await lift();
    await key("Escape");
    await glided("Escape", now);
    await mouse(app, "mouseReleased", held, 0);
    assert.deepEqual(names(), now);
    held = await lift();
    await mouse(app, "mouseReleased", held, 0);
    const top = [last, ...now.slice(0, 3)];
    await glided("Drop", top);
    await settle("the drop kept", () => J(names()) === J(top));
    await app.run(`(${grip(last)}.focus(), true)`);
    await key("ArrowDown");
    const second = [now[0], last, now[1], now[2]];
    await glided("ArrowDown", second);
    await settle("moved down", () => J(names()) === J(second));
    await key("ArrowUp");
    await glided("ArrowUp", top);
    await settle("moved up", () => J(names()) === J(top));
    assert.equal(await app.run(`document.activeElement === ${grip(last)}`), true);
  } finally {
    await s.close();
  }
});

test("a finger moves a row by its grip alone; anywhere else it scrolls the page", async (t) => {
  const s = await start({ width: 390, height: 844, finger: true, signal: t.signal });
  const { app, names } = s;
  try {
    await open(app, "sandboxes");
    await app.until(`${listed}.length === 4`, 20_000);
    const now = names();
    await rowsStill(app);
    const from = await middle(app, grip(now[0]));
    assert.ok(from.w >= 44 && from.h >= 44, `a finger's target: ${J(from)}`);
    assert.equal(await app.run(`getComputedStyle(${grip(now[0])}).touchAction`), "none");
    assert.notEqual(await app.run(`getComputedStyle(${row(now[0])}.querySelector('button.us-row')).touchAction`), "none", "the rest of the row scrolls");
    const [mine, third] = [await at(app, row(now[0])), await at(app, row(now[2]))];
    // Its lower edge a little past the third one's middle, and no further: a row whose line wraps is taller than the rest.
    const to = from.y + (third.y - mine.bottom) + 8;
    const touch = (type, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: from.x, y }] });
    await touch("touchStart", from.y);
    for (const y of [from.y + 12, (from.y + to) / 2, to]) await touch("touchMove", y);
    await app.until(`!!document.querySelector('.sbx-held')`, 5_000);
    await touch("touchEnd");
    const want = [now[1], now[2], now[0], now[3]];
    await settle("the order kept", () => J(names()) === J(want));
  } finally {
    await s.close();
  }
});

test("Capacity: one limit on them all, jobs' and threads' under Advanced, for every provider and for one", async (t) => {
  const s = await start({ width: 1440, height: 900, signal: t.signal });
  const { app, ws, idOf } = s;
  try {
    const jobs = () => ws().sandbox_jobs ?? {};
    await open(app, "sandboxes");
    await app.until(`!!${row("Advanced")}`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.us-page section[data-sec-name="Jobs"]')`), false, "Capacity holds jobs' limit");
    assert.deepEqual(await app.run(chips), ["Jobs 16", "Threads Unlimited"], "as it is with nothing set");
    await flip(app, "Unlimited");
    await settle("a number", () => typeof jobs().sandboxes_at_once === "number");
    await app.until(`!!${row("Max sandboxes")}?.querySelector('input.us-step-n')`, 10_000);
    await type(app, "Max sandboxes", "50");
    await settle("50", () => jobs().sandboxes_at_once === 50);
    await app.until(`JSON.stringify(${chips}) === '["Jobs 50","Threads 50"]'`, 10_000);
    await app.run(`(${row("Advanced")}.querySelector(':scope > button').click(), true)`);
    await app.until(`!!${row("Max jobs")} && !!${row("Max threads")}`, 5_000);
    const line = (name) => app.run(`(${row(name)}?.querySelector('.us-row-s')?.textContent ?? '').trim()`);
    const has = (name) => app.run(`!!${row(name)}`);
    // Under a number, one row for each kind, up to that number: nothing says Unlimited beside a limit.
    assert.deepEqual([await has("Unlimited jobs"), await has("Unlimited threads"), await has("Custom limits")], [false, false, false]);
    assert.equal(await line("Max sandboxes"), "Jobs and threads together");
    assert.deepEqual([await line("Max jobs"), await line("Max threads")], ["Same as Max sandboxes", "Same as Max sandboxes"]);
    await type(app, "Max jobs", "200");
    await sleep(500);
    assert.equal(await app.run(`${row("Max jobs")}.querySelector('input.us-step-n').value`), "50", "never past the one it is under");
    assert.equal(jobs().at_once, undefined);
    await type(app, "Max jobs", "20");
    await settle("jobs' own", () => jobs().at_once === 20);
    await app.until(`!${row("Max jobs")}?.querySelector('.us-row-s')?.textContent.trim() && !!${row("Custom limits")}`, 10_000);
    // Back at the most, it is no number of its own again: it follows Max sandboxes from here on.
    await type(app, "Max jobs", "50");
    await settle("following again", () => jobs().at_once === undefined);
    await type(app, "Max sandboxes", "60");
    await settle("60", () => jobs().sandboxes_at_once === 60);
    await app.until(`${row("Max jobs")}?.querySelector('input.us-step-n')?.value === '60'`, 10_000);
    await type(app, "Max threads", "20");
    await settle("threads' own", () => jobs().threads_at_once === 20);
    await app.until(`!!${row("Custom limits")}`, 10_000);
    await app.run(`([...${row("Custom limits")}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Reset').click(), true)`);
    await settle("threads' own gone", () => jobs().threads_at_once === undefined && jobs().sandboxes_at_once === 60);
    // Unlimited on again is as it began: jobs held to their default, no word of its own kept.
    await flip(app, "Unlimited");
    await settle("as with none set", () => jobs().sandboxes_at_once === undefined && jobs().at_once === undefined);
    await app.until(`!!${row("Unlimited jobs")} && ${row("Max jobs")}?.querySelector('input.us-step-n')?.value === '16'`, 10_000);
    assert.equal(await has("Max threads"), false, "threads unlimited: their switch alone");

    const id = idOf("Jobs Cloud");
    await open(app, "sandboxes", id);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent === 'Jobs Cloud' && !!${row("Advanced")}`, 20_000);
    assert.deepEqual(await app.run(chips), ["Jobs 8", "Threads Unlimited"]);
    await flip(app, "Unlimited");
    await app.until(`!!${row("Max sandboxes")}?.querySelector('input.us-step-n')`, 10_000);
    await type(app, "Max sandboxes", "30");
    await settle("its own 30", () => jobs().providers?.[id]?.max_sandboxes === 30);
    await app.until(`JSON.stringify(${chips}) === '["Jobs 30","Threads 30"]'`, 10_000);
    assert.doesNotMatch(await app.run("document.querySelector('.us-page').textContent"), /·|sbx_/);
  } finally {
    await s.close();
  }
});

const VIEWS = SHOTS ? [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]] : [["desktop", 1440, 900, false]];
/** What a row's own fill is drawn on: the nearest ground under it that is painted. */
const ground = (el) => `(() => { let e = ${el}.parentElement; while (e && /^(rgba\\(0, 0, 0, 0\\)|transparent)$/.test(getComputedStyle(e).backgroundColor)) e = e.parentElement; return e ? getComputedStyle(e).backgroundColor : ''; })()`;
for (const [view, width, height, finger] of VIEWS) {
  test(`a row held between two others parts them, and shows as lifted in Ink and Paper (${view})`, async (t) => {
    const s = await start({ width, height, finger, signal: t.signal });
    const { app, names } = s;
    try {
      for (const path of [["sandboxes"], []]) {
        await open(app, ...path);
        await app.until(`${listed}.length === 4`, 20_000);
        const list = path.length ? "providers" : "places";
        const now = names();
        await rowsStill(app);
        const from = await middle(app, grip(now[3]));
        const [second, mine] = [await at(app, row(now[1])), await at(app, row(now[3]))];
        // A little under the second one's top: held off its slot, and no neighbour's words cut.
        const y = from.y + (second.top + (second.bottom - second.top) * 0.12 - mine.top);
        const touch = (type, points) => app.send("Input.dispatchTouchEvent", { type, touchPoints: points });
        if (finger) {
          await touch("touchStart", [{ x: from.x, y: from.y }]);
          for (const to of [from.y - 12, (from.y + y) / 2, y]) await touch("touchMove", [{ x: from.x, y: to }]);
        } else {
          await mouse(app, "mousePressed", from);
          for (const to of [from.y - 12, (from.y + y) / 2, y]) await mouse(app, "mouseMoved", { x: from.x, y: to });
        }
        await app.until(`${row(now[3])}?.classList.contains('sbx-held') && ${row(now[3])}.querySelector('.us-row-v')?.textContent.trim() === '#2 Failover'`, 5_000);
        await parted(app);
        for (const mode of ["ink", "paper"]) {
          await inMode(app, mode);
          const [fill, under] = [await app.run(`getComputedStyle(${row(now[3])}, '::before').backgroundColor`), await app.run(ground(row(now[3])))];
          assert.notEqual(fill, under, `the lift shows in ${mode}`);
          if (SHOTS) await shot(app, `${view}-${mode}-drag-${list}`);
        }
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.until(`!document.querySelector('.sbx-held')`, 5_000);
        if (finger) await touch("touchEnd", []);
        else await mouse(app, "mouseReleased", { x: from.x, y }, 0);
        await sleep(300);
        assert.deepEqual(names(), now);
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page li[data-provider]')].filter((li) => li.style.transform || 'settling' in li.dataset).length`), 0, "every row lies where it stands");
        // The grip under the keyboard: a fill, as the app draws no outline.
        await app.run(`(document.activeElement?.blur(), ${grip(now[1])}.focus(), true)`);
        assert.equal(await app.run(`${grip(now[1])}.matches(':focus-visible')`), true);
        for (const mode of ["ink", "paper"]) {
          await inMode(app, mode);
          const g = await drawn(app, now[1]);
          assert.ok(!CLEAR.test(g.color) && g.color !== (await app.run(ground(grip(now[1])))), `the focus shows in ${mode}: ${J(g)}`);
          assert.match(g.own, CLEAR, "the fill alone, never the whole target");
          assert.deepEqual({ target: g.target, width: g.width, height: g.height, gap: g.gap, off: g.off, offY: g.offY }, { ...GRIP[view], width: "24px", height: "32px", off: 0, offY: 0 }, `${view}, ${mode}`);
          if (mode === "ink") console.log(`grip ${view} ${list}: ${J(g)}`);
          if (SHOTS) await shot(app, `${view}-${mode}-focus-${list}`);
        }
        // A mouse on the grip: its own fill, and the row's under it still lit.
        if (!finger) {
          await app.run("(document.activeElement?.blur(), true)");
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await at(app, `${row(now[1])}.querySelector('.us-row-n')`)) });
          await sleep(300);
          const lit = `(() => { const c = getComputedStyle(${row(now[1])}.querySelector('.us-row'), '::before'); return { fill: c.backgroundColor, insetInlineStart: c.insetInlineStart, grip: getComputedStyle(${grip(now[1])}).zIndex }; })()`;
          for (const mode of ["ink", "paper"]) {
            await inMode(app, mode);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await at(app, `${row(now[1])}.querySelector('.us-row-n')`)) });
            await sleep(300);
            const onRow = await app.run(lit);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await at(app, grip(now[1]))) });
            await sleep(300);
            assert.equal(await app.run(`${grip(now[1])}.matches(':hover') && !${row(now[1])}.querySelector('.us-row').matches(':hover')`), true);
            const onGrip = await app.run(lit);
            assert.ok(!CLEAR.test(onGrip.fill), `the row stays lit in ${mode}: ${J(onGrip)}`);
            assert.deepEqual(onGrip, onRow, "as with the pointer on its words");
            assert.deepEqual([onGrip.insetInlineStart, onGrip.grip], ["-36px", "1"]);
            const g = await drawn(app, now[1]);
            assert.ok(!CLEAR.test(g.color) && g.color !== onGrip.fill, `the grip's own fill shows on it in ${mode}: ${J(g)}`);
            console.log(`hover ${mode} ${list}: ${J({ row: onGrip, grip: g.color })}`);
            if (SHOTS && path.length) await shot(app, `${view}-${mode}-hover-grip`);
          }
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
        }
        if (path.length) continue;
        // The names stand in one column past the grips; the way into the area, no provider, on the section's own edge.
        const left = (name) => app.run(`${row(name)}.querySelector('.us-row-n').getBoundingClientRect().left`);
        assert.equal(Math.round((await left(now[0])) - (await left("Providers and capacity"))), view === "phone" ? 32 : 28);
      }
    } finally {
      await s.close();
    }
  });
}

for (const [view, width, height, finger] of VIEWS) {
  test(`a thread with no sandbox to be had waits as one for a machine does, in its thread and the Queue (${view})`, async (t) => {
    const s = await start({ width, height, finger, signal: t.signal });
    const { app, idOf } = s;
    try {
      const home = idOf("Home Sandbox");
      ok(app.hub, "sandbox_provider.update", { provider: home, max_sandboxes: 1 });
      const threads = ["Load test the gateway", "Rebuild the search index", "Draft the release notes"].map((title) => {
        const id = madeId(ok(app.hub, "thread.create", { title, harness: "claude-code" }));
        ok(app.hub, "thread.set_target", { thread: id, target: `sandbox:${home}` });
        ok(app.hub, "thread.send", { thread: id, text: "Go" });
        return id;
      });
      const waiting = () => rowsOf(app.hub, "queue_entry").filter((e) => e.waits_for?.kind === "sandbox");
      await settle("two to wait", () => waiting().length === 2, 40_000);
      assert.deepEqual([...new Set(waiting().map((e) => e.waits_for.provider))], [home]);
      const mine = waiting()[0].who.thread;
      assert.ok(threads.includes(mine));

      await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(mine)} } }), true)`);
      const said = "(document.querySelector('.slw')?.textContent ?? '')";
      await app.until(`${said}.includes('Waiting for a sandbox slot') && ${said}.includes('Home Sandbox (1 of 1)')`, 20_000);
      assert.match(await app.run(said), /#\d in queue/);
      assert.deepEqual(await app.run("[...document.querySelectorAll('.slw .btn')].map((b) => b.textContent.trim())"), ["Run next", "View queue", "Cancel wait"]);
      await shoot(app, view, "thread");

      // Jobs wait beside it, for a provider that runs one at a time.
      const cloud = idOf("Jobs Cloud");
      ok(app.hub, "sandbox_provider.update", { provider: cloud, max_jobs: 1 });
      const jobs = ["cargo test --workspace", "npm run build", "npm run lint"].map((command) => {
        const id = madeId(asThread(app.hub, "job.start", { thread: threads[0], command, sandbox: { upload: false, provider: cloud } }, threads[0]));
        assert.ok(id, `${command} taken`);
        return id;
      });
      const jobRow = (id) => rowsOf(app.hub, "job").find((j) => j.id === id);
      await settle("the first job placed", () => !!jobRow(jobs[0])?.placement, 30_000);

      await app.run("([...document.querySelectorAll('.slw .btn')].find((b) => b.textContent.trim() === 'View queue').click(), true)");
      const queue = "(document.querySelector('.main.s10h')?.textContent ?? '')";
      await app.until(`${queue}.includes('2 queued') && ${queue}.includes('1 of 1') && ${queue}.includes('1 of 1 jobs')`, 20_000);
      assert.match(await app.run(queue), /1 of 1 slots/, "Running says how full it is");
      // The sandboxes' own group opened, and its first thread.
      const group = "[...document.querySelectorAll('.main.s10h ol.qgs > .qg')].find((g) => g.querySelector('.qh')?.textContent.includes('Home Sandbox'))";
      await app.run(`((g) => { const b = g.querySelector('.qh'); if (b.getAttribute('aria-expanded') === 'false') b.click(); return true; })(${group})`);
      await app.until(`!!(${group})?.querySelector('.qeb')`, 5_000);
      await app.run(`((${group}).querySelector('.qeb').click(), true)`);
      await app.until(`/Run next/.test((${group}).textContent) && /Take out of the queue/.test((${group}).textContent)`, 5_000);
      // An open entry's buttons start under its name, and stand nearer it than the next entry.
      const act = await app.run(`(() => { const e = (${group}).querySelector('.qeb'), li = e.closest('.qe'), b = li.querySelector('.qda .btn').getBoundingClientRect(); return { name: e.querySelector('.qn .one').getBoundingClientRect().left, button: b.left, above: b.top - li.querySelector('.qda').getBoundingClientRect().top, below: li.querySelector('.qda').getBoundingClientRect().bottom - b.bottom }; })()`);
      assert.ok(Math.abs(act.name - act.button) <= 1 && act.below === 12 && act.above <= 12, J(act));
      // A job said to run next goes first among those waiting, and says so.
      const pool = "[...document.querySelectorAll('.main.s10h ol.qgs > .qg')].find((g) => g.querySelector('.qh')?.textContent.includes('Jobs Cloud'))";
      await app.run(`((g) => { const b = g.querySelector('.qh'); if (b.getAttribute('aria-expanded') === 'false') b.click(); return true; })(${pool})`);
      const waitingJobs = `[...(${pool}).querySelectorAll('.qe .qn .one')].map((n) => n.textContent.trim())`;
      await app.until(`JSON.stringify(${waitingJobs}) === '["npm run build","npm run lint"]'`, 10_000);
      await app.run(`([...(${pool}).querySelectorAll('.qeb')][1].click(), true)`);
      await app.until(`!!(${pool}).querySelector('.qda .qb')`, 5_000);
      await app.run(`((b) => { b.focus(); b.click(); return true; })((${pool}).querySelector('.qda .qb'))`);
      await settle("the job said next", () => !!jobRow(jobs[2])?.run_next);
      await app.until(`JSON.stringify(${waitingJobs}) === '["npm run lint","npm run build"]' && (${pool}).querySelector('.qda .qb')?.textContent.trim() === 'Up next'`, 10_000);
      assert.equal(await app.run(`document.activeElement === (${pool}).querySelector('.qda .qb')`), true, "the entry stays open, and the focus on it");
      await shoot(app, view, "queue");

      await open(app);
      await app.until(`(${row("Home Sandbox")}?.textContent ?? '').includes('2 queued') && ${row("Home Sandbox")}.textContent.includes('1 thread')`, 20_000);
      await app.run("(document.querySelector('.us-page .sbxs').scrollIntoView({ block: 'center' }), true)");
      if (SHOTS) assert.match(await app.run("document.querySelector('.us-page').textContent"), /Pill hub/, "the hub by a name a person knows: see SHOTS above");
      await shoot(app, view, "places");
      await open(app, "sandboxes");
      await app.until(`(document.querySelector('.sbxcap .us-sec-note')?.textContent ?? '').includes('4 queued')`, 20_000);
      await shoot(app, view, "providers");
      // Advanced open: with no most, each kind's switch and its number; with one, a number each.
      const advanced = async (name) => {
        await app.run(`(document.querySelector('.sbxcap').scrollIntoView({ block: 'center' }), true)`);
        await shoot(app, view, name);
      };
      await app.run(`(${row("Advanced")}.querySelector(':scope > button').click(), true)`);
      await app.until(`!!${row("Unlimited jobs")} && !!${row("Unlimited threads")}`, 5_000);
      await advanced("advanced-unlimited");
      ok(app.hub, "sandbox_provider.reorder", { sandboxes_at_once: 50, jobs_at_once: 20 });
      await app.until(`!${row("Unlimited jobs")} && ${row("Max jobs")}?.querySelector('input.us-step-n')?.value === '20' && ${row("Max threads")}?.querySelector('input.us-step-n')?.value === '50'`, 10_000);
      await advanced("advanced-max");
      ok(app.hub, "sandbox_provider.reorder", { sandboxes_at_once: 0, jobs_at_once: 0 });
      await open(app, "sandboxes", home);
      await app.until(`(document.querySelector('.sbxcap .us-sec-note')?.textContent ?? '').includes('1 of 1 live')`, 20_000);
      // The one being made is not the provider's to list yet: Active says it is starting, never that none runs.
      const active = "document.querySelector('.us-page section[data-sec-name=\"Active\"]')";
      await app.until(`(${active}?.querySelector('.us-sec-note')?.textContent ?? '').trim() === '1 starting'`, 20_000);
      assert.equal(await app.run(`/No sandboxes running/.test(${active}.textContent) || !!${active}.querySelector('input[type=search]')`), false);
      await app.run(`(${active}.scrollIntoView({ block: 'start' }), true)`);
      await shoot(app, view, "provider");
      await app.run(`(${row("Advanced")}.querySelector(':scope > button').click(), true)`);
      await app.until(`!!${row("Max jobs")}`, 5_000);
      await advanced("provider-advanced");
      assert.ok((await app.run("document.documentElement.scrollWidth - document.documentElement.clientWidth")) <= 1, "nothing past the screen");

      // Taken out of the queue from its thread: it waits no more, and the other still does.
      await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(mine)} } }), true)`);
      await app.until("!!document.querySelector('.slw')", 20_000);
      await app.run("([...document.querySelectorAll('.slw .btn')].find((b) => b.textContent.trim() === 'Cancel wait').click(), true)");
      await settle("one left", () => waiting().length === 1);
      assert.notEqual(waiting()[0].who.thread, mine);
      // The limit raised lets the last one in by itself.
      ok(app.hub, "sandbox_provider.update", { provider: home, max_sandboxes: 2 });
      await settle("none waiting", () => waiting().length === 0, 30_000);
    } finally {
      await s.close();
    }
  });
}
