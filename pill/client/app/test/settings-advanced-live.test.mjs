// Settings' Advanced parts (`token_efficiency_settings_ui`) on a real hub, in Chrome: shut until asked for, each row the
// one command it sends and the hub's row after it, a saved value no preset names kept, the search opening the part its
// row is in, a role's sheet, and a thread's own prompt cache in its More under a finger. And a hub that does not say the
// part draws none of it. The words and numbers with no page: settings-advanced.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, ownThread } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const one = (hub, kind, id) => rows(hub, kind).find((r) => (r.id ?? r.project) === id);
/** The hub's row once `ok` holds of it. */
async function kept(read, ok, what) {
  for (let i = 0; i < 100; i++) {
    const row = read();
    if (row && ok(row)) return row;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(`${what}: ${J(read())}`);
}
async function appOn(features, signal, opts = {}) {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    return await openApp({ signal, quiet: true, hover: true, ...opts });
  } finally {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  }
}
/** Roles as it was, where a role's Advanced is in its Edit sheet (roles/Roles.tsx). The redesign's own: roles-page.test.mjs. */
const ROLES_AS_WAS = "redpill,-roles_ux_v2";
/** A row's control by the row's name: General's ledger and a project's alike. */
const rowOf = (name) => `[...document.querySelectorAll('.main .us-row, .main .pjr')].find((r) => (r.querySelector('.us-row-n') ?? r.querySelector('.pjr-n > span'))?.textContent.trim() === ${J(name)})`;
const select = (name) => `${rowOf(name)}?.querySelector('select')`;
const choose = (sel, value) => `(() => { const s = ${sel}; s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value; })()`;
const options = (sel) => `[...${sel}.options].map((o) => o.textContent)`;
const press = (sel) => `(() => { ${sel}.click(); return true; })()`;
const byId = (id) => `document.getElementById(${J(id)})`;

/** Every option a choice offers, picked one after another and each kept by the hub: none it would refuse. */
async function everyOption(app, name, read, field, map = Number) {
  const values = await app.run(`[...${select(name)}.options].map((o) => o.value)`);
  assert.ok(values.length > 1, name);
  const first = await app.run(`${select(name)}.value`);
  for (const v of [...values.filter((x) => x !== first), first]) {
    await app.run(choose(select(name), v));
    await kept(read, (r) => r[field] === map(v), `${name}: ${v}`);
    await app.until(`${select(name)}?.value === ${J(v)}`, 5_000);
  }
}
const same = (v) => v;

test("General's Advanced: shut, then idle compaction, every option taken and what is not set never sent", { timeout: 240_000 }, async (t) => {
  const app = await appOn("redpill", t.signal);
  try {
    const ws = () => rows(app.hub, "workspace")[0]?.idle_compact ?? {};
    await app.run(`location.hash = '#/settings/general'`);
    await app.until(`!!${byId("gen-adv")}`, 20_000);
    assert.equal(await app.run(`${byId("gen-adv")}.getAttribute('aria-expanded')`), "false", "shut");
    assert.equal(await app.run(`!!${rowOf("Auto-compact idle threads")}`), false);
    await app.run(press(byId("gen-adv")));
    await app.until(`!!${select("Auto-compact idle threads")}`);
    assert.deepEqual(await app.run(options(select("Auto-compact idle threads"))), ["Off", "Waiting only", "All"]);
    assert.equal(await app.run(`!!${rowOf("Minimum context")}`), false, "off: nothing under it");
    await app.run(choose(select("Auto-compact idle threads"), "waiting"));
    // The mode alone: the other two go on following the hub's own defaults.
    const only = await kept(ws, (c) => c.mode === "waiting", "waiting");
    assert.ok(only.lead_ms == null && only.min_tokens == null, J(only));
    await app.until(`${select("Time before cache expires")}?.value === '30000' && ${select("Minimum context")}?.value === '30000'`);
    // Two in one go: the second is built on the first, not on the row as it was.
    await app.run(`(${choose(select("Time before cache expires"), "60000")}, ${choose(select("Minimum context"), "80000")})`);
    await kept(ws, (c) => c.lead_ms === 60_000 && c.min_tokens === 80_000 && c.mode === "waiting", "both kept");
    await everyOption(app, "Time before cache expires", ws, "lead_ms");
    await everyOption(app, "Minimum context", ws, "min_tokens");
    // Off keeps them for the next time it is on.
    await app.run(choose(select("Auto-compact idle threads"), "off"));
    await kept(ws, (c) => c.mode === "off" && c.lead_ms === 60_000 && c.min_tokens === 80_000, "off keeps the rest");
    await app.until(`!${rowOf("Minimum context")}`);
    await everyOption(app, "Auto-compact idle threads", ws, "mode", same);
    // Set elsewhere to a value no preset names: offered, chosen, and kept when another field changes.
    cmd(app.hub, "workspace.set_idle_compact", { mode: "idle", lead_ms: 90_000, min_tokens: 12_345 });
    await app.until(`${select("Time before cache expires")}?.value === '90000' && ${select("Minimum context")}?.value === '12345'`, 15_000);
    assert.ok((await app.run(options(select("Time before cache expires")))).includes("1 min 30 s"));
    await app.run(choose(select("Auto-compact idle threads"), "waiting"));
    await kept(ws, (c) => c.mode === "waiting" && c.lead_ms === 90_000 && c.min_tokens === 12_345, "a custom value kept");
  } finally {
    await app.close();
  }
});

test("a project's Advanced parts: every option of each row kept, a change undone before its answer; the search opens the part", { timeout: 300_000 }, async (t) => {
  const app = await appOn("redpill", t.signal);
  try {
    const project = app.world.projects[0];
    const policy = () => one(app.hub, "project", project)?.check_in_policy ?? {};
    const review = () => one(app.hub, "wiki_review_schedule", project) ?? {};
    cmd(app.hub, "wiki.review_schedule_set", { project, cadence: "off" });
    await app.run(`location.hash = ${J(`#/settings/projects/${project}`)}`);
    await app.until(`!!${byId("pj-hc-adv")} && !!${byId("pj-wr-adv")}`, 20_000);
    for (const id of ["pj-hc-adv", "pj-wr-adv"]) assert.equal(await app.run(`${byId(id)}.getAttribute('aria-expanded')`), "false", id);

    await app.run(press(byId("pj-hc-adv")));
    await app.until(`!!${select("Batch events for")}`);
    assert.deepEqual(await app.run(`['Batch events for', 'Pause after empty check-ins', 'Wake idle threads for'].map((n) => [...document.querySelectorAll('.pjr select')].find((s) => s.getAttribute('aria-label') === n).value)`), ["180", "15", "overlap_only"], "the hub's defaults");

    // Changed and at once changed back, the hub's answers held: both go, in order, and what is drawn follows each.
    await app.run(`(() => {
      const p = __pill.the(), send = p.send.bind(p);
      window.__held = [];
      p.send = (name, args, more) => {
        if (name !== 'project.set_check_in_policy') return send(name, args, more);
        let give;
        const answer = new Promise((r) => (give = r));
        window.__held.push({ args, go: () => send(name, args, more).answer.then(give) });
        return { answer };
      };
      window.__letGo = async () => { p.send = send; for (const h of window.__held) await h.go(); return window.__held.map((h) => h.args); };
      return true;
    })()`);
    const drawn = `[${select("Batch events for")}.value, ${select("Batch events for")}.parentElement.querySelector('.sel-v').textContent.trim()]`;
    await app.run(choose(select("Batch events for"), "300"));
    await app.until(`(${drawn}).join() === '300,5 min'`, 3_000);
    await app.run(choose(select("Batch events for"), "180"));
    await app.until(`(${drawn}).join() === '180,3 min'`, 3_000);
    assert.equal(await app.run(`window.__held.length`), 2, "the undo went too");
    assert.equal(policy().event_coalesce_secs ?? null, null, "neither has reached the hub");
    const sent = await app.run(`window.__letGo()`);
    assert.deepEqual(sent.map((a) => a.event_coalesce_secs), [300, 180]);
    await kept(policy, (p) => p.event_coalesce_secs === 180, "as it was left");
    await app.until(`(${drawn}).join() === '180,3 min'`, 3_000);

    await everyOption(app, "Batch events for", policy, "event_coalesce_secs");
    await everyOption(app, "Pause after empty check-ins", policy, "empty_micro_backoff_mins");
    await everyOption(app, "Wake idle threads for", (() => { const p = policy(); return { stale_work_idle_wakes: "overlap_only", ...p }; }), "stale_work_idle_wakes", same);
    const sw = (name) => `${rowOf(name)}?.querySelector('[role=switch]')`;
    // Turned at once, before the hub's answer.
    assert.equal(await app.run(`(${press(sw("Reuse the task's Hive thread"))}, new Promise((r) => requestAnimationFrame(() => r(${sw("Reuse the task's Hive thread")}.getAttribute('aria-checked')))))`), "false");
    await kept(policy, (p) => p.route_item_events_to_owner === false && p.event_coalesce_secs === 180, "route off, the rest as it was");
    await app.run(press(sw("Check in on events")));
    await kept(policy, (p) => p.micro_check_ins === false, "events off");
    await app.until(`!${rowOf("Batch events for")} && !!${rowOf("Wake idle threads for")}`);

    // Reviews Off: nothing refreshes pages early, so no row says when.
    await app.run(press(byId("pj-wr-adv")));
    await app.until(`!!${select("Compact when over")}`);
    assert.equal(await app.run(`!!${rowOf("Refresh outdated pages")}`), false);
    await app.run(choose(`document.querySelector('select[aria-label="How often, Wiki review"]')`, "every_day"));
    await app.until(`!!${select("Refresh outdated pages")}`, 5_000);
    assert.equal((await app.run(options(select("Refresh outdated pages")))).at(-1), "At next review");
    await everyOption(app, "Refresh outdated pages", review, "incremental_debounce_mins");
    await everyOption(app, "Compact when over", review, "warm_compact_over");
    await everyOption(app, "Fresh discussion over", review, "max_context_tokens");
    await app.run(press(sw("Compact after review")));
    const done = await kept(review, (r) => r.warm_compact === false, "warm off");
    assert.equal(done.cadence, "every_day", "how often is as it was");
    await app.until(`!${rowOf("Compact when over")}`);
    assert.equal(await app.run(`[...document.querySelectorAll('.u-toast-t')].some((e) => e.textContent.trim() === 'Not saved')`), false);

    // The search: a row in a shut part, and one not drawn while its switch is off, which lands on the switch.
    const find = async (q, name) => {
      await app.run(`location.hash = '#/settings/general'`);
      await app.until(`!!document.querySelector('.us-page #us-t')`, 15_000);
      await app.run(`location.hash = ${J(`#/settings/projects/${project}`)}`);
      await app.until(`${byId("pj-wr-adv")}?.getAttribute('aria-expanded') === 'false'`, 15_000);
      await app.run(`(() => { const i = document.querySelector('.us-side input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(q)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      const hit = `[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === ${J(name)})`;
      await app.until(`!!${hit}`, 10_000);
      await app.run(press(hit));
    };
    const landed = (name) => `(() => { const r = ${rowOf(name)}; if (!r || !r.contains(document.activeElement)) return false; const b = r.getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; })()`;
    await find("rotate review", "Fresh discussion over");
    await app.until(landed("Fresh discussion over"), 10_000);
    assert.equal(await app.run(`${byId("pj-hc-adv")}.getAttribute('aria-expanded')`), "false", "only the part it is in");
    await find("coalescing", "Batch events for");
    await app.until(landed("Check in on events"), 10_000);
    // One drawn only with reviews on a schedule: with none, the switch beside it.
    cmd(app.hub, "wiki.review_schedule_set", { project, cadence: "off" });
    await find("watch-path", "Refresh outdated pages");
    await app.until(landed("Compact after review"), 10_000);
    // Under the project's own name, each row once: the first few, then the rest behind "more".
    const pname = await app.run(`__pill.the().row('project', ${J(project)}).name`);
    await app.run(`(() => { const i = document.querySelector('.us-side input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'advanced'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const group = `[...document.querySelectorAll('.us-side .us-side-g')].find((g) => g.querySelector('.us-side-h')?.textContent.trim() === ${J(pname)})`;
    const names = `[...(${group}?.querySelectorAll('.us-side-row') ?? [])].map((b) => b.textContent.trim())`;
    await app.until(`(${names}).at(-1) === '5 more'`, 10_000);
    await app.run(`(${group}.querySelector('.us-side-more').click(), true)`);
    await app.until(`(${names}).length === 9`, 5_000);
    assert.equal(new Set(await app.run(names)).size, 9, "each row once");
  } finally {
    await app.close();
  }
});

test("a role's sheet: the prompt cache on Claude Code alone, a fresh session, set, said shut, and cleared", { timeout: 180_000 }, async (t) => {
  const app = await appOn(ROLES_AS_WAS, t.signal);
  try {
    const project = app.world.projects[0];
    const role = (name) => rows(app.hub, "role").find((r) => r.scope?.project === project && r.name.toLowerCase() === name);
    await app.run(`location.hash = ${J(`#/p/${project}/roles`)}`);
    const edit = (name) => `document.querySelector('.rlc[aria-labelledby="rl-${role(name).id}"] .rl-edit')`;
    const trigger = `document.querySelector('.rl-sh .adv-t')`;
    const field = (label) => `document.querySelector('.rl-sh .adv-b select[aria-labelledby="' + [...document.querySelectorAll('.rl-sh .adv-b .rl-shk')].find((k) => k.textContent.trim() === ${J(label)})?.id + '"]')`;
    const open = async (name) => {
      await app.until(`!!${edit(name)}`, 20_000);
      await app.run(press(edit(name)));
      await app.until(`!!${trigger}`);
    };
    const saveIt = async () => {
      await app.run(press(`document.querySelector('.rl-sh .u-btn.pri')`));
      await app.until(`!document.querySelector('.rl-sh .adv-t')`, 10_000);
    };
    await open("hive");
    assert.equal(await app.run(`${trigger}.textContent.trim()`), "Advanced", "nothing said while it is as usual");
    await app.run(press(trigger));
    await app.until(`!!${field("Prompt cache lifetime")} && !!${field("Fresh session when idle over")}`);
    await app.run(`(${choose(field("Prompt cache lifetime"), "1h")}, ${choose(field("Fresh session when idle over"), "150000")})`);
    await saveIt();
    await kept(() => role("hive"), (r) => r.prompt_cache_ttl === "1h" && r.auto_rotate_over === 150_000, "set");
    await app.until(`__pill.the().row('role', ${J(role("hive").id)})?.prompt_cache_ttl === '1h'`, 10_000);
    await open("hive");
    assert.equal(await app.run(`${trigger}.querySelector('.adv-s').textContent`), "Cache 1h · Fresh over 150k");
    await app.run(press(trigger));
    await app.until(`!!${field("Prompt cache lifetime")}`);
    await app.run(`(${choose(field("Prompt cache lifetime"), "")}, ${choose(field("Fresh session when idle over"), "0")})`);
    await saveIt();
    await kept(() => role("hive"), (r) => !r.prompt_cache_ttl && !r.auto_rotate_over, "cleared");
    // Every option of both, taken by the hub.
    await open("hive");
    await app.run(press(trigger));
    await app.until(`!!${field("Prompt cache lifetime")}`);
    const valuesOf = (label) => app.run(`[...${field(label)}.options].map((o) => o.value)`);
    const every = { ttl: await valuesOf("Prompt cache lifetime"), over: await valuesOf("Fresh session when idle over") };
    assert.deepEqual([every.ttl.length, every.over.length], [3, 5]);
    for (let i = 0; i < every.over.length; i++) {
      const [ttl, over] = [every.ttl[(i + 1) % every.ttl.length], every.over[(i + 1) % every.over.length]];
      if (i) {
        await open("hive");
        await app.run(press(trigger));
        await app.until(`!!${field("Prompt cache lifetime")}`);
      }
      await app.run(`(${choose(field("Prompt cache lifetime"), ttl)}, ${choose(field("Fresh session when idle over"), over)})`);
      await saveIt();
      await kept(() => role("hive"), (r) => (r.prompt_cache_ttl ?? "") === ttl && (r.auto_rotate_over ?? 0) === Number(over), `${ttl || "automatic"}, ${over}`);
      await app.until(`(__pill.the().row('role', ${J(role("hive").id)})?.auto_rotate_over ?? 0) === ${Number(over)} && (__pill.the().row('role', ${J(role("hive").id)})?.prompt_cache_ttl ?? '') === ${J(ttl)}`, 10_000);
    }
    // One on Codex has no prompt cache to set.
    await open("tester");
    await app.run(press(trigger));
    await app.until(`!!${field("Fresh session when idle over")}`);
    assert.equal(await app.run(`!!${field("Prompt cache lifetime")}`), false);
  } finally {
    await app.close();
  }
});

test("a thread's own prompt cache in its More, under a finger on a phone: opened in place, picked, its role's again", { timeout: 180_000 }, async (t) => {
  const app = await appOn("redpill", t.signal, { hover: false, width: 390, height: 844 });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const thread = await ownThread(app, "Prompt cache check", app.world.projects[0]);
    const item = (words) => `[...document.querySelectorAll('[role=menu] .mi')].find((m) => m.textContent.trim().startsWith(${J(words)}))`;
    // Only once a finger would reach it: a phone's toast stands over the header's buttons until it goes.
    const tap = async (sel) => {
      const b = await app.until(`(() => { const e = ${sel}; if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return r.width && e.contains(document.elementFromPoint(x, y)) ? { x, y, h: r.height } : null; })()`, 15_000);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: b.x, y: b.y }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      return b;
    };
    const more = `[...document.querySelectorAll('.thh button[aria-label="More"]')].find((b) => b.getClientRects().length)`;
    const pick = async (words) => {
      await tap(more);
      await app.until(`!!${item("Prompt cache")}`, 10_000);
      assert.equal(await app.run(`(() => { const all = [...document.querySelectorAll('[role=menu] .mi')].map((m) => m.textContent.trim()); return all[all.findIndex((w) => w.startsWith('Prompt cache')) + 1]; })()`), "Move to", "the last before Move to");
      assert.equal(await app.run(`!!${item("5 minutes")}`), false, "its choices shut each time the menu opens");
      const line = await tap(item("Prompt cache"));
      assert.ok(line.h >= 44, `a finger's row: ${line.h}`);
      await app.until(`!!${item("5 minutes")}`, 5_000);
      assert.equal(await app.run(`${item("Prompt cache")}.textContent.trim()`), "Prompt cache", "open, the ticked choice says it");
      const at = await tap(item(words));
      assert.ok(at.h >= 44, `a finger's choice: ${at.h}`);
      await app.until(`!${item("Prompt cache")}`, 5_000);
    };
    await pick("1 hour");
    await kept(() => one(app.hub, "thread", thread.id ?? thread), (r) => r.prompt_cache_ttl === "1h", "an hour");
    await app.until(`[...document.querySelectorAll('.u-toast-t')].some((e) => e.textContent.trim() === 'Prompt cache: 1 hour')`, 5_000);
    await pick("5 minutes");
    await kept(() => one(app.hub, "thread", thread.id ?? thread), (r) => r.prompt_cache_ttl === "5m", "five minutes");
    await pick("Automatic");
    await kept(() => one(app.hub, "thread", thread.id ?? thread), (r) => !r.prompt_cache_ttl, "its role's again");
  } finally {
    await app.close();
  }
});

test("a role's Advanced on a phone: a press brings both its fields into view over the sheet's foot", { timeout: 120_000 }, async (t) => {
  const app = await appOn(ROLES_AS_WAS, t.signal, { hover: false, width: 390, height: 844 });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    const hive = rows(app.hub, "role").find((r) => r.scope?.project === project && r.name === "hive");
    await app.run(`location.hash = ${J(`#/p/${project}/roles`)}`);
    const edit = `document.querySelector('.rlc[aria-labelledby="rl-${hive.id}"] .rl-edit')`;
    await app.until(`!!${edit}`, 20_000);
    await app.run(press(edit));
    const trigger = `document.querySelector('.rl-sh .adv-t')`;
    await app.until(`!!${trigger}`);
    await new Promise((r) => setTimeout(r, 600));
    // As a finger finds it: scrolled to, then pressed; nothing scrolls after that but the app.
    const at = await app.run(`(() => { ${trigger}.scrollIntoView({ block: 'end' }); const r = ${trigger}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await app.until(`(() => { const box = document.querySelector('.rl-sh .u-sheet-b').getBoundingClientRect(); const all = [...document.querySelectorAll('.rl-sh .adv-b select')].map((s) => s.getBoundingClientRect()); return all.length === 2 && all.every((r) => r.top >= box.top && r.bottom <= box.bottom + 0.5); })()`, 5_000);
  } finally {
    await app.close();
  }
});

test("a hub that does not say the part draws none of it", { timeout: 120_000 }, async (t) => {
  const app = await appOn("none", t.signal);
  try {
    const project = app.world.projects[0];
    await app.run(`location.hash = '#/settings/general'`);
    await app.until(`!!${rowOf("Auto-settle")}`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.adv').length`), 0);
    await app.run(`location.hash = ${J(`#/settings/projects/${project}`)}`);
    await app.until(`!!${byId("pj-hc")} && !!${byId("pj-wr")}`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.adv').length`), 0);
  } finally {
    await app.close();
  }
});
