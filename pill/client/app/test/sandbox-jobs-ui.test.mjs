// Sandbox jobs at a glance in Settings, Places, Cloud sandboxes (settings/Sandboxes.tsx, `#/settings/places/sandboxes`),
// against a real hub: how many sandbox jobs run of the most at once and how many wait, the most at once changed in
// place (`sandbox_provider.reorder`'s `jobs_at_once`), and on each provider's page its jobs of its own cap, its overflow
// (only behind a provider that takes heavy jobs: the first to take them never does) and its minutes against a budget, each changed from its row
// (`sandbox_provider.update`), a count held to its bounds and a budget that is no number said. At the default, the most
// at once is the heavy-job providers' caps together (16 at least); set below that total, or holding back jobs a
// provider has room for, it says so. The same numbers a thread reads in `places_list` (`sandbox_jobs`). Never a raw id, and never a mid-dot, in what a
// person reads.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

// Cloud sandboxes' Jobs section is drawn only on a hub that does not offer Capacity in its place
// (`settings/Sandboxes.tsx`): the demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-sandbox_capacity_limits" });

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rowsOf = (hub, kind) => {
  const out = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(out) ? out : (out?.result ?? [])).map((r) => r?.row ?? r);
};

/** Opens a Settings address (`#/settings/<area>/<path>`, UNIFIED_SPEC 7.12) and waits for its page's name. */
async function openSettings(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}

const PLUGIN = `#!/bin/sh
case "$1" in
  describe) printf '%s\\n' '{"api":1,"name":"Pool","secrets":[],"fields":{"active_count":true}}' ;;
  count) printf '%s\\n' '{"active":0}' ;;
  *) printf '%s\\n' '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;

test("Cloud sandboxes: jobs running of the most at once, each provider's cap, overflow and budget, changed in place", async (t) => {
  const app = await openApp({ signal: t.signal });
  const dir = mkdtempSync(join(tmpdir(), "pill-sbx-jobs-"));
  try {
    for (const name of ["Home Pool", "Spare Pool"]) {
      const plugin = join(dir, `pill-sandbox-${name.split(" ")[0].toLowerCase()}`);
      writeFileSync(plugin, PLUGIN);
      chmodSync(plugin, 0o755);
      const out = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin, use_for_heavy_jobs: true });
      assert.equal(out.ok, true, `${name} added: ${J(out)}`);
    }
    const ws = () => rowsOf(app.hub, "workspace")[0];
    const idOf = (name) => ws().sandbox_providers.find((p) => p.name === name).id;
    const spare = idOf("Spare Pool");
    const set = cmd(app.hub, "sandbox_provider.update", { provider: spare, max_jobs: 3, overflow: "when_full", daily_minutes: 120 });
    assert.equal(set.ok, true, J(set));

    // Settings is a place (UNIFIED_SPEC 7.12, Cloud sandboxes): the page "Cloud sandboxes" holds "Jobs" (its note the
    // jobs running of the most and those queued, its row "Max at once", a count from 1 to 10000 that holds at once, and Unlimited), and
    // each provider's page (`#/settings/places/sandboxes/<provider>`) its own "Jobs", noted with its jobs line, and
    // "Budget".
    const title = (words) => app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(words)}`, 15_000);
    const section = (name) => `document.querySelector('.us-page section.us-sec[data-sec-name=${J(name)}]')`;
    const note = (name) => `(${section(name)}?.querySelector('.us-sec-note')?.textContent ?? '').trim()`;
    const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    const count = (name) => `${row(name)}?.querySelector('input.us-step-n')`;
    const lineOf = (name) => app.run(`(${row(name)}?.querySelector('.us-row-s')?.textContent ?? '').trim()`);
    /** Types a number in a count's box and leaves it, as a person does: it holds at once (7.12). */
    const typeCount = (name, v) => app.run(`(() => { const i = ${count(name)}; i.focus(); i.value = ${J(v)}; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const settle = async (ok) => {
      for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
      return ok();
    };
    const cloudPage = async () => {
      await openSettings(app, "places", "sandboxes");
      await title("Cloud sandboxes");
    };
    const providerPage = async (name, id = idOf(name)) => {
      await openSettings(app, "places", "sandboxes", id);
      await title(name);
    };
    const clean = async (what) => {
      const text = await app.run(`document.querySelector('.us-page').textContent`);
      assert.doesNotMatch(text, /sbx_[0-9A-Z]{6}/, `${what}: no raw id`);
      assert.doesNotMatch(text, /·/, `${what}: no mid-dot`);
    };

    await cloudPage();
    await app.until(`${note("Jobs")} === '0 of 16 jobs running, 0 queued'`, 20_000);
    assert.equal(await app.run(`${section("Jobs")}.querySelector('.us-sec-note').getAttribute('role') ?? ${section("Jobs")}.querySelector('.us-sec-note').getAttribute('aria-live')`), null, "polled counts are not announced");
    // Heavy-job providers 8 + 3 under the floor: the default is 16, and nothing is held back.
    assert.equal(await app.run(`${count("Max at once")}.value`), "16");
    assert.equal(await lineOf("Max at once"), "", "no default named and no cap note while nothing is held");
    // Its scope said once, by Unlimited above it (2+ providers), never again under Max at once.
    assert.equal(await lineOf("Unlimited"), "All providers");

    // Each provider: its jobs of its cap, its overflow, its minutes against a budget, as its page's "Jobs" note.
    await providerPage("Spare Pool", spare);
    await app.until(`${note("Jobs")} === '0 of 3, overflow when full, 0 of 120 min today'`, 20_000);
    await clean("Spare Pool");
    // Overflow is said and offered only behind a provider that takes heavy jobs (`behindHeavy`), never by place alone.
    // The demo's own provider is first and takes none: Home Pool, second, is the first heavy-job provider, so it never
    // takes overflow; Spare Pool, behind it, does (its note above, its Overflow row below). Neither does the demo's own, first of all.
    const jobsLabels = () => app.run(`[...${section("Jobs")}.querySelectorAll('.us-row-n')].map((l) => l.textContent.trim())`);
    const [firstOne, second] = ws().sandbox_providers;
    assert.notEqual(firstOne.name, "Home Pool");
    assert.notEqual(firstOne.use_for_heavy_jobs, true, "the demo's own takes no heavy jobs");
    assert.equal(second.name, "Home Pool");
    await providerPage("Home Pool");
    await app.until(`${note("Jobs")} === '0 of 8'`, 20_000);
    const homeLabels = await jobsLabels();
    assert.ok(homeLabels.includes("Max jobs at once") && !homeLabels.includes("Overflow"), `the first heavy-job provider offers no overflow: ${J(homeLabels)}`);
    await providerPage(firstOne.name, firstOne.id);
    await app.until(`/^\\d+ (?:of \\d+|running, unlimited)/.test(${note("Jobs")})`, 20_000);
    assert.doesNotMatch(await app.run(note("Jobs")), /overflow/, "the first never takes overflow");
    // The first provider's own limits offer no overflow.
    const firstLabels = await jobsLabels();
    assert.ok(firstLabels.includes("Max jobs at once") && !firstLabels.includes("Overflow"), J(firstLabels));

    // No 64 ceiling: 99 is kept as it is. Out of range: a count from 1 to 10000 holds what it can (7.12; the ledger's
    // count), never a number past it; past that is Unlimited.
    await cloudPage();
    await app.until(`!!${count("Max at once")}`, 20_000);
    await typeCount("Max at once", "99");
    assert.equal(await app.run(`${count("Max at once")}.value`), "99");
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === 99), J(ws().sandbox_jobs));
    await app.until(`${note("Jobs")} === '0 of 99 jobs running, 0 queued'`, 20_000);
    await typeCount("Max at once", "20000");
    assert.equal(await app.run(`${count("Max at once")}.value`), "10000");
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === 10000), J(ws().sandbox_jobs));
    assert.equal(await app.run(`${row("Max at once")}.querySelector('[aria-label="One more"]').disabled`), true, "nothing past 10000");

    // Unlimited, from its switch: kept as the word, the count gone while it holds; off is the default again.
    const flip = (name) => app.run(`(() => { const s = ${row(name)}?.querySelector('[role=switch]'); s?.click(); return !!s; })()`);
    assert.equal(await app.run(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked')`), "false");
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === "unlimited"), J(ws().sandbox_jobs));
    await app.until(`${note("Jobs")} === '0 jobs running, unlimited, 0 queued'`, 20_000);
    await app.until(`!${row("Max at once")}`, 20_000);
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === undefined), J(ws().sandbox_jobs));
    await app.until(`${count("Max at once")}?.value === '16'`, 20_000);

    // Set below the heavy-job providers' total (8 + 3): said on the row.
    await typeCount("Max at once", "4");
    await app.until(`${note("Jobs")} === '0 of 4 jobs running, 0 queued'`, 20_000);
    await app.until(`(${row("Max at once")}?.querySelector('.us-row-s')?.textContent ?? '').includes('below provider total (11)')`, 20_000);
    assert.equal(await lineOf("Max at once"), "Default 16, below provider total (11)");

    // The most at once, changed in place: the workspace keeps it, and the note says it.
    await typeCount("Max at once", "24");
    await app.until(`${note("Jobs")} === '0 of 24 jobs running, 0 queued'`, 20_000);
    assert.equal(ws().sandbox_jobs.at_once, 24);
    await app.until(`!/below provider total/i.test(${row("Max at once")}?.querySelector('.us-row-s')?.textContent ?? '')`, 20_000);
    assert.equal(await lineOf("Max at once"), "Default 16", "above the providers' total: its default alone");

    // A provider's own limits, on its page: its cap and its budget changed, its overflow shown behind Home Pool.
    await providerPage("Spare Pool", spare);
    await app.until(`!!${count("Max jobs at once")}`, 20_000);
    const labels = await app.run(`[...document.querySelectorAll('.us-page .us-rows .us-row-n')].map((l) => l.textContent.trim())`);
    for (const want of ["Max jobs at once", "Overflow", "Daily minutes", "Monthly minutes"]) assert.ok(labels.includes(want), `${want} in ${J(labels)}`);
    // Not a number: put back as it was, nothing sent.
    await typeCount("Max jobs at once", "lots");
    assert.equal(await app.run(`${count("Max jobs at once")}.value`), "3");
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(ws().sandbox_jobs.providers[spare].max_jobs, 3);
    await typeCount("Max jobs at once", "5");
    assert.ok(await settle(() => ws().sandbox_jobs.providers[spare].max_jobs === 5), J(ws().sandbox_jobs));
    // The budget: a text in its sheet; one that is no number is said under the field and nothing is sent.
    assert.equal(await app.run(`${row("Daily minutes")}.querySelector('.us-row-v').textContent.trim()`), "120");
    assert.equal(await lineOf("Daily minutes"), "Used today: 0 of 120 minutes");
    await app.run(`${row("Daily minutes")}.querySelector('.us-row-go').click()`);
    const sheet = `document.querySelector('.u-sheet')`;
    await app.until(`${sheet}?.querySelector('.u-sheet-h')?.textContent.includes('Daily minutes') && !!${sheet}.querySelector('input')`, 10_000);
    const typeIn = (v) => app.run(`(() => { const i = ${sheet}.querySelector('input'); i.value = ${J(v)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const saveSheet = () => app.run(`${sheet}.querySelector('.u-sheet-f .u-btn.pri').click()`);
    await typeIn("lots");
    await saveSheet();
    await app.until(`/Daily minutes is 0 to \\d+, or blank for no budget/.test(${sheet}?.querySelector('.u-field-h[role=alert]')?.textContent ?? '')`, 10_000);
    assert.equal(ws().sandbox_jobs.providers[spare].daily_minutes, 120);
    await typeIn("");
    await saveSheet();
    await app.until(`!${sheet}`, 20_000);
    assert.ok(await settle(() => ws().sandbox_jobs.providers[spare].daily_minutes === undefined), "a blank budget is none");
    const limits = ws().sandbox_jobs.providers[spare];
    assert.equal(limits.max_jobs, 5);
    assert.equal(limits.overflow, "when_full");
    await app.until(`${note("Jobs")} === '0 of 5, overflow when full'`, 20_000);
    await app.until(`${row("Daily minutes")}?.querySelector('.us-row-v')?.textContent.trim() === 'None'`, 10_000);

    // The provider set Unlimited from its own switch: kept as the word, its count gone, its line says it; the
    // workspace, with no Max at once of its own, follows it (unlimited too). Off is its default (8) again.
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs.providers[spare]?.max_jobs === "unlimited"), J(ws().sandbox_jobs));
    await app.until(`${note("Jobs")} === '0 running, unlimited, overflow when full'`, 20_000);
    await app.until(`!${row("Max jobs at once")}`, 20_000);
    // Max at once was set to 24 above: its own number still caps it, and said as that.
    await cloudPage();
    await app.until(`${note("Jobs")} === '0 of 24 jobs running, 0 queued'`, 20_000);
    assert.equal(await lineOf("Max at once"), "Below provider total (unlimited)", "an unlimited default said once");
    // Left unset, it follows the unlimited provider.
    assert.equal(cmd(app.hub, "sandbox_provider.reorder", { jobs_at_once: 0 }).ok, true);
    await cloudPage();
    await app.until(`${note("Jobs")} === '0 jobs running, unlimited, 0 queued'`, 20_000);
    assert.equal(await lineOf("Unlimited"), "Unlimited provider");
    assert.equal(await app.run(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked')`), "true");
    // The workspace switch off while its default is unlimited sets its floor (16); on again is the default again (0),
    // never a pinned "unlimited", so it keeps following its providers.
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === 16), J(ws().sandbox_jobs));
    await app.until(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'false'`, 5_000);
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs?.at_once === undefined), J(ws().sandbox_jobs));
    await app.until(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`, 5_000);
    // Turned off on its page, once the polled count has seen it unlimited: off at once and stays off, its count back
    // at its default and its jobs line read again (never a bounce back on for a poll's length).
    await providerPage("Spare Pool", spare);
    await app.until(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`, 20_000);
    await app.until(`${note("Jobs")} === '0 running, unlimited, overflow when full'`, 20_000);
    assert.equal(await flip("Unlimited"), true);
    assert.ok(await settle(() => ws().sandbox_jobs.providers[spare]?.max_jobs === undefined), J(ws().sandbox_jobs));
    await app.until(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'false' && ${count("Max jobs at once")}?.value === '8' && ${note("Jobs")} === '0 of 8, overflow when full'`, 1_500);
    for (let i = 0; i < 6; i++) {
      await new Promise((r) => setTimeout(r, 1_000));
      assert.equal(await app.run(`${row("Unlimited")}?.querySelector('[role=switch]')?.getAttribute('aria-checked')`), "false", `still off ${i + 1}s on`);
    }

    // Back to the default with heavy-job providers 8 + 20: the default rises to their total.
    assert.equal(cmd(app.hub, "sandbox_provider.update", { provider: spare, max_jobs: 20 }).ok, true);
    assert.equal(cmd(app.hub, "sandbox_provider.reorder", { jobs_at_once: 0 }).ok, true);
    await cloudPage();
    await app.until(`${note("Jobs")} === '0 of 28 jobs running, 0 queued'`, 20_000);
    assert.equal(await app.run(`${count("Max at once")}.value`), "28");
    assert.equal(await lineOf("Max at once"), "", "no other number chosen: no default named");

    // Jobs a provider has room for, held back by Max at once (the stand-in): said on the row and on that provider's
    // page, never on one that is full.
    await app.run(`window.__pill.sandboxJobs.fixture()`);
    await app.until(`(${row("Max at once")}?.querySelector('.us-row-s')?.textContent ?? '').includes('waiting with provider room')`, 20_000);
    assert.equal(await lineOf("Max at once"), "Default 20, 1 waiting with provider room, below provider total (20)");
    assert.equal(await app.run(note("Jobs")), "11 of 11 jobs running, 5 queued");
    // A provider skipped for now says so on its row (7.12): cooling down, or failing in the fault colour.
    const providerRows = await app.run(`[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')].map((li) => [li.querySelector('.us-row-n')?.textContent.trim(), li.querySelector('.us-row-v')?.textContent.trim() ?? '', !!li.querySelector('.us-row-v.fault')])`);
    assert.deepEqual(providerRows.find(([n]) => n === "Spare Pool"), ["Spare Pool", "Cooling down", false], J(providerRows));
    assert.ok(providerRows.some(([, v, fault]) => v === "Failing" && fault), J(providerRows));
    await clean("Cloud sandboxes");
    const all = await app.run(`[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li .us-row-n')].map((n) => n.textContent.trim())`);
    const ids = [...ws().sandbox_providers.map((p) => [p.name, p.id]), ["Spare pool", "sbx_01STANDIN0000000000000001"], ["Burst pool", "sbx_01STANDIN0000000000000002"]];
    assert.deepEqual(all, ids.map(([n]) => n));
    const lines = [];
    for (const [name, id] of ids) {
      await providerPage(name, id);
      await app.until(`/^\\d+ (?:of \\d+|running, unlimited)/.test(${note("Jobs")})`, 20_000);
      lines.push(await app.run(note("Jobs")));
      await clean(name);
    }
    assert.equal(lines[0], "8 of 8, 3 waiting", J(lines));
    // Home Pool is the first heavy-job provider (the demo's own takes none): held by Max at once, and no overflow.
    assert.match(lines[1], /^3 of 4, 1 waiting, held by Max at once, 104 of 120 min today, /, J(lines));
    assert.doesNotMatch(lines[1], /overflow/, J(lines));
    assert.equal(lines.filter((l) => /held by Max at once/.test(l)).length, 1, J(lines));
    // A provider with room and a job waiting while it is out of capacity: said so, never held by Max at once. Behind
    // Home Pool, its overflow is said.
    assert.match(lines[2], /^0 of 8, 1 waiting, overflow when full, .*budget used, out of capacity$/, J(lines));
    // Every heavy-job provider behind the first says its overflow; the first two never do.
    assert.deepEqual(lines.map((l) => /overflow/.test(l)), [false, false, true, true, true], J(lines));
    assert.ok(lines.some((l) => /skipped after failures$/.test(l)), J(lines));

    // The jobs line: held by Max at once only for jobs the hub counts as held (`cap_blocked`), never for room alone.
    const line = (j) => app.run(`window.__pill.sandboxJobs.line(${J(j)})`);
    const cooling = await line({ running: 1, max: 4, queued: 1, cap_blocked: 0, cooling_s: 12 });
    assert.match(cooling, /out of capacity/, cooling);
    assert.doesNotMatch(cooling, /held by Max at once/, cooling);
    assert.equal(await line({ running: 3, max: 4, queued: 1, cap_blocked: 1 }), "3 of 4, 1 waiting, held by Max at once");
    assert.doesNotMatch(await line({ running: 2, max: 4, queued: 1, cap_blocked: 0 }), /held by Max at once/, "room alone is not held");
    assert.doesNotMatch(await line({ running: 2, max: 4, queued: 1, over_budget: true }), /held by Max at once/, "an older hub without cap_blocked");
    assert.equal(await line({ running: 1, max: 2, queued: 3, cap_blocked: 1 }), "1 of 2, 3 waiting, 1 held by Max at once", "some held, some waiting");
    // The cap note: held alone (Max at once unset, or not below the providers' total) says the held jobs alone.
    const capNote = (now) => app.run(`window.__pill.sandboxJobs.note(${J(now)})`);
    const base = { running: 4, max: 4, hub_max: 16, queued: 2, providers: [] };
    assert.equal(await capNote({ ...base, max_set: false, cap_blocked: 2, providers_max: 12 }), "2 waiting with provider room");
    assert.equal(await capNote({ ...base, max_set: true, cap_blocked: 2, providers_max: 4 }), "2 waiting with provider room");
    assert.equal(await capNote({ ...base, max_set: true, cap_blocked: 0, providers_max: 12 }), "Below provider total (12)");
    assert.equal(await capNote({ ...base, max_set: true, cap_blocked: 2, providers_max: 12 }), "2 waiting with provider room, below provider total (12)");
    assert.equal(await capNote({ ...base, max_set: false, cap_blocked: 0, providers_max: 12 }), "");
    await cloudPage();
    await clean("Cloud sandboxes");
    await app.run(`window.__pill.sandboxJobs.clear()`);
  } finally {
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
