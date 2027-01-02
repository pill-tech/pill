// Fleet updates (spec 19) on a stand-in fleet (src/fleet/fixture.ts): the "Update available" banner (shown, waved
// away per version, opening Settings at Updates), and Updates, an area of Settings of its own at `#/settings/updates`
// (UNIFIED_SPEC 7.12, Updates; Settings 15 and Delta 5): "Version" with "Running" (the hub's version), "What's new" and
// the release track, "Check for updates"; "{v} available" with what taking it touches (the hub alone, or the hub and its
// nodes, interrupting running threads: only that asks first) and its notes as a page of their own; the update named by
// how it stands, a count of nodes with no wave or "0 of 0" ever shown, the hub's own update said as such, "Updated to"
// said once as a section's name, the hub "Stays on" its version with its reason, the breaker's reason, Pause, Resume and
// Cancel as the commands they are; the section "Nodes" only while it matters, capped and filtered, each node's version
// in Places' nodes table; and the node list read every three seconds only while a rollout moves. No mid-dot anywhere,
// and never a hub's or a node's own words: why in fixed words per code, versions as released, a failed check said as
// one. The release track only when the hub offers Redpill (`PILL_HUB_REDPILL`), or while the workspace is on it, so
// there is always a way back to Stable. Check for updates asks the hub to look now (`fleet.check`), once per click
// while a look is under way.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
// Settings is a place (UNIFIED_SPEC 7.12): Updates is its own area, the page's one column under the bar.
const UPD = `document.querySelector('.us-page .us-col[aria-label="Updates"]')`;
/** A section of the page by its name. */
const SEC = (name) => `${UPD}?.querySelector('section.us-sec[data-sec-name="${name}"]')`;
/** "{v} available", the release on offer. */
const AVAIL = `${UPD}?.querySelector('section.upv')`;
/** The update's own section, named by how it stands; its state on the note's marker. */
const ROLL = `${UPD}?.querySelector('section.upu')`;
const rollState = `${UPD}?.querySelector('[data-row=rollout]')?.dataset.state`;
const rollName = `${ROLL}?.querySelector('.us-sec-h h2')?.textContent`;
/** The row "Running": its name, how the last look stands, and the version. */
const RUN = `(${UPD}?.querySelector('li.upr-run'))`;
const NODES = SEC("Machines");
/** A row of a section by its name, and its value and second line. */
const row = (within, name) => `[...(${within}?.querySelectorAll('li') ?? [])].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const value = (within, name) => `(${row(within, name)})?.querySelector('.us-row-v')?.textContent`;
const line = (within, name) => `(${row(within, name)})?.querySelector('.us-row-s')?.textContent`;
/** The nodes table, row by row, read by its columns' names. */
const NODE_ROWS = `(() => {
  const t = ${NODES}?.querySelector('table');
  if (!t) return null;
  const cols = [...t.querySelectorAll('thead th')].map((th) => th.textContent);
  return [...t.querySelectorAll('tbody tr')].map((tr) => {
    const c = [...tr.children].map((x) => x.textContent);
    const at = (n) => (cols.indexOf(n) < 0 ? '' : c[cols.indexOf(n)]);
    return { name: at('Machine'), version: at('Version'), reason: at('Reason'), state: at('State') };
  });
})()`;
/** Each node's version beside its system in Places' nodes table. */
const PVER = `[...document.querySelectorAll('.us-page .nds li.ndr')].some((tr) => tr.querySelector('.pver')?.textContent === '0.2.4')`;
const CONFIRM = `document.querySelector('.pcf')`;
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const click = (within, words) => `(${button(within, words)}).click()`;
const sent = (app) => app.run(`JSON.parse(JSON.stringify(__pill.fleet.sent()))`);
/** How many times "Updated to" is said on the page: once, as a section's name (the owner's delta 5). */
const updatedTo = (app) => app.run(`(${UPD}.textContent.match(/Updated to/g) ?? []).length`);

/** Opens Settings at Updates (`#/settings/updates`). */
async function updates(app) {
  await app.run(`(location.hash = '#/settings/updates', true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent === 'Updates' && !!${UPD}`, 15_000);
}
/** Leaves Settings for Home: the page Updates is gone. */
const close = async (app) => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!${UPD}`);
};
/** Places' nodes table, then back to Updates. */
async function placesTable(app) {
  await app.run(`(location.hash = '#/settings/places', true)`);
  await app.until(`!!document.querySelector('.us-page .nds')`, 15_000);
}
/** Where focus is, for a failed focus check. */
const focusAt = (app) => app.run(`(() => { const a = document.activeElement; return a ? a.tagName + '.' + a.className + (a.id ? '#' + a.id : '') + ' ' + (a.textContent ?? '').trim().slice(0, 40) : 'none'; })()`);
/** Focus is on Check for updates; says where it is if not. */
const onCheck = async (app) => assert.equal(await app.run(`document.activeElement === ${UPD}.querySelector('[data-check]')`), true, `focus is on ${await focusAt(app)}, not Check for updates`);
const noDot = async (app, where) => assert.doesNotMatch(await app.run(`${where}?.textContent ?? ''`), /·/, `a mid-dot in ${where}`);
/** What's new (7.12, Updates), its column, the notes of a release on offer in it, and its section "Release". */
const WN = `document.querySelector(${J(`.us-page .us-col[aria-label="What's new"]`)})`;
const WN_NOTES = `${WN}?.querySelector('.upr .pfnb')`;
const WN_REL = `${WN}?.querySelector('section.us-sec[data-sec-name="Release"]')`;
/** What's new's sections and the notes' block, in order: "notes" for the block. */
const WN_ORDER = `[...(${WN}?.children ?? [])].filter((e) => e.matches('section.us-sec, .upr')).map((e) => e.matches('.upr') ? 'notes' : e.dataset.secName)`;
/** "Earlier updates", row by row: name and value. */
const EARLIER = `[...(${WN}?.querySelector('section.us-sec[data-sec-name="Earlier updates"]')?.querySelectorAll('.us-rows > li') ?? [])].map((li) => [li.querySelector('.us-row-n')?.textContent.trim(), li.querySelector('.us-row-v')?.textContent.trim() ?? ''])`;
/** The row "What's new" on Updates: its button, and its value (the version on offer, "New", or nothing). */
const WN_ROW = `${UPD}?.querySelector('[data-detail-key=whats-new]')`;
const WN_VALUE = `((${row(SEC("Version"), "What's new")})?.querySelector('.us-row-v')?.textContent ?? '')`;
/** Any row "Release notes" left on Updates, by the section it stands in: none since spec v2. */
const NOTES_ROWS = `[...(${UPD}?.querySelectorAll('li') ?? [])].filter((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Release notes').map((li) => li.closest('section')?.className ?? '')`;
/** Back: the page's own (opened cold, the sidebar folded), else the sidebar header's beside it (#38479). */
const BACK = `document.querySelector('.us-page > .u-bar .u-cr-it[data-parent]>.u-cr-a')`;
/**
 * The hub's feed (`GET /whats-new.json`) stood in, read each time it is asked: what the hub runs (`current_version`,
 * moved by the test as the hub's update ends) and its releases, newest first. The demo hub's own feed is empty.
 * `__feedWait`: how long it takes to answer (ms), for what the page shows meanwhile.
 */
const FEED_STAND_IN = (current) => `(() => {
  const rel = (version, title) => ({ version, released_at: '2026-12-09', title, summary: 'What ' + version + ' brings.', highlights: [{ id: 'h-' + version, title: 'Steadier', description: 'Words.' }], sections: [] });
  window.__feed = { schema: 1, channel: 'stable', current_version: ${J(current)}, releases: [rel('0.3.1', 'Machines catch up'), rel('0.3.0', 'Calmer threads'), rel('0.2.4', 'Faster search'), rel('0.2.3', 'Steadier sign-in')] };
  const f = window.__fetchReal ?? window.fetch;
  window.__fetchReal = f;
  window.fetch = (u, o) => String(u?.url ?? u).endsWith('/whats-new.json')
    ? new Promise((r) => setTimeout(() => r(new Response(JSON.stringify(window.__feed), { status: 200, headers: { 'content-type': 'application/json' } })), window.__feedWait ?? 0))
    : f(u, o);
  return true;
})()`;

test("Update available: a quiet banner to Updates, waved away per version, gone while that version rolls out", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`), false, "a banner with no release found");

    step("a release found: the banner (no live region; said by the app's announcer), the version and its headline, View update and Dismiss");
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]')`);
    const shown = await app.run(`(() => { const u = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]'); return {
      inRegion: !!u.closest('[aria-live]:not([aria-live=off]), [role=status], [role=alert], [role=log], output'),
      text: u.querySelector('.u-toast-t').textContent,
      buttons: [...u.querySelectorAll('button')].map((b) => b.getAttribute('aria-label') ?? b.textContent.trim()),
    }; })()`);
    assert.deepEqual(shown, { inRegion: false, text: "0.3.0 is available", buttons: ["Dismiss", "View update"] });
    assert.equal(await app.run(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] .u-toast-s').textContent`), "Calmer threads");
    await app.until(`document.querySelector('[data-announcer=polite]')?.textContent === '0.3.0 is available'`, 5_000);
    await noDot(app, `document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`);

    step("View opens Settings at Updates, its page's name focused");
    await app.run(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] .u-toast-a').focus(); document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] .u-toast-a').click()`);
    await app.until(`location.hash === '#/settings/updates' && !!${UPD} && document.activeElement?.id === 'us-t'`, 15_000);
    assert.equal(await app.run(`document.querySelector('.us-page #us-t').textContent`), "Updates");
    await close(app);
    // View put the toast away (its action, not a dismissal): the release is not waved away, so offered again it shows.
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`), false, "View put the toast away");
    await app.run(`__pill.fleet.clear()`);
    await sleep(300);
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]')`);

    step("over What's new (and Updates) it is not drawn: the page says it; left without View update or Dismiss, it is back");
    const TOAST = `!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`;
    for (const [at, up] of [["#/settings/updates/whats-new", `${WN_NOTES}?.querySelector('.pfn-t')`], ["#/settings/updates", AVAIL]]) {
      await app.run(`(location.hash = ${J(at)}, true)`);
      await app.until(`!!${up} && !${TOAST}`, 15_000).catch(async () => assert.fail(`${at}: the toast over the page: ${await app.run(TOAST)}`));
      await sleep(400);
      assert.equal(await app.run(TOAST), false, `${at}: the toast came back over the page`);
      // Another area of Settings is no page of it: drawn there as anywhere else.
      await app.run(`(location.hash = '#/settings/general', true)`);
      await app.until(TOAST, 10_000);
      await app.run(`(location.hash = ${J(at)}, true)`);
      await app.until(`!!${up} && !${TOAST}`, 15_000);
      await close(app);
      await app.until(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available] .u-toast-t')?.textContent === '0.3.0 is available'`, 5_000);
    }

    step("\"Update ready\" is drawn over What's new all the same");
    await app.run(`(location.hash = '#/settings/updates/whats-new', true)`);
    await app.until(`!!${WN_NOTES}?.querySelector('.pfn-t') && !${TOAST}`, 15_000);
    await app.run(`__pill.showUpdate("9.9.9")`);
    await app.until(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready] .u-toast-t')?.textContent === 'Update ready'`, 5_000);
    await app.run(`__pill.showUpdate(null)`);
    await app.until(`!${TOAST}`, 5_000);

    step("found while What's new is open: said by the announcer, not drawn");
    await app.run(`__pill.fleet.clear()`);
    await app.run(`(() => { const r = document.querySelector('[data-announcer=polite]'); window.__said = []; new MutationObserver((ms) => { for (const m of ms) for (const n of m.addedNodes) window.__said.push(n.textContent); }).observe(r, { childList: true, subtree: true }); return true; })()`);
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "catchup" })`);
    await app.until(`window.__said.includes('0.3.1 is available')`, 5_000).catch(async () => assert.fail(`said: ${J(await app.run(`window.__said`))}`));
    assert.equal(await app.run(TOAST), false, "drawn over What's new");
    await app.run(`__pill.fleet.clear()`);
    await close(app);
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]')`, 5_000);

    step("Dismissed: gone, and stays gone for the same version");
    await app.run(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] button[aria-label=Dismiss]').click()`);
    await app.until(`!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`);
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`), false, "a dismissed release came back");

    step("a rollout of it under way: no banner either");
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`), false, "a banner while the release rolls out");
    // The bundle's own "Update ready" still comes first, as before.
    await app.run(`__pill.showUpdate("9.9.9")`);
    await app.until(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] .u-toast-t')?.textContent === 'Update ready'`);
    await app.run(`__pill.showUpdate(null); __pill.fleet.clear()`);
  } finally {
    await app.close();
  }
});

test("a release found is said once: round trips to the hub while it is offered never say it again over what was said since", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const made = ["Said once A", "Said once B", "Said once C"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const SEC = `.col section[aria-label="Threads"]`;
    const LIST = `[...document.querySelectorAll(${J(`${SEC} li.trw[data-thread-id]`)})].map((li) => li.dataset.threadId)`;
    await app.until(`(() => { const l = ${LIST}; return ${J(made)}.every((id) => l.includes(id)); })()`, 20_000);
    // Everything the announcer says from here on, in order.
    await app.run(`(() => { const r = document.querySelector('[data-announcer=polite]'); window.__said = []; new MutationObserver((ms) => { for (const m of ms) for (const n of m.addedNodes) window.__said.push(n.textContent); }).observe(r, { childList: true, subtree: true }); return true; })()`);

    step("a release found (the banner reads the hub's status, new on every round trip): said once");
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]')`);
    await app.until(`window.__said.includes('0.3.0 is available')`, 5_000);

    step("threads moved by Alt+Down: each a round trip to the hub, each move said, the offer never again");
    for (let i = 0; i < 2; i++) {
      const id = (await app.run(LIST))[0];
      const n = await app.run(`window.__said.length`);
      assert.ok(await app.run(`(() => { const el = document.querySelector(${J(SEC)} + ' li.trw[data-thread-id="${id}"] .row'); if (!el) return false; el.focus(); el.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', altKey: true, bubbles: true, cancelable: true })); return true; })()`));
      await app.until(`${LIST}[1] === ${J(id)}`, 10_000);
      await app.until(`window.__said.slice(${n}).some((t) => / moved to 2 of \\d+$/.test(t))`, 5_000);
    }
    // The hub has answered each move (the status posted again) by now.
    await sleep(1_500);
    const said = await app.run(`window.__said`);
    assert.equal(said.filter((t) => / is available$/.test(t)).length, 1, `the offer said once: ${J(said)}`);
    assert.ok(said.filter((t) => / moved to 2 of \d+$/.test(t)).length >= 2, `each move said: ${J(said)}`);
    assert.match(await app.run(`document.querySelector('[data-announcer=polite]').textContent`), / moved to 2 of \d+$/, "the last move's words stay");
  } finally {
    await app.close();
  }
});

test("Updates: the hub's version, the release and its notes, Update that asks before interrupting threads, and steering the rollout", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await app.run(`__pill.fleet.fixture({ state: "available", known: ${J(known)} })`);
    await updates(app);

    step("Updates is an area of Settings of its own (Settings 15), never a part of Places");
    assert.equal(await app.run(`document.querySelector('.us-side .us-side-row[aria-current=page]')?.textContent.trim()`), "Updates");

    step("running, the release, its notes a page of their own");
    await app.until(`!!${AVAIL}`);
    // "Running" with the version and never "Up to date" while a release waits, What's new, then Check for updates.
    assert.deepEqual(await app.run(`[...${SEC("Version")}.querySelectorAll('.us-rows > li .us-row-n')].map((n) => n.textContent)`), ["Running", "What's new", "Auto-update", "Notifications"]);
    assert.equal(await app.run(`${RUN}.textContent`), "Running0.2.4");
    assert.equal(await app.run(`!!${SEC("Version")}.querySelector('.us-acts [data-check]')`), true, "no Check for updates");
    // What it touches beside when it was released: the hub and its nodes; Update.
    assert.equal(await app.run(`${AVAIL}.querySelector('.us-sec-h h2').textContent`), "0.3.0 available");
    assert.equal(await app.run(value(AVAIL, "Released")), "3 h ago");
    await app.until(`/^Hub and \\d+ machines$/.test(${value(AVAIL, "Applies to")} ?? '')`);
    assert.equal(await app.run(`${AVAIL}.querySelector('[data-scope]').dataset.scope`), "nodes");
    // "Interrupts" says how many threads it stops, while any run (7.12, Updates).
    const interrupts = await app.run(`${AVAIL}.querySelector('[data-interrupts]')?.textContent ?? null`);
    if (interrupts !== null) assert.match(interrupts, /^\d+ running threads?$/);
    assert.equal(await app.run(`!!(${button(AVAIL, "Update")})`), true, "no Update");
    // The notes are What's new's (spec v2: "just add it to whats new"), never a fold open on this page: its row carries
    // the version on offer, and no row "Release notes" is left anywhere.
    assert.equal(await app.run(`!!${UPD}.querySelector('details')`), false, "a fold on the page");
    assert.equal(await app.run(WN_VALUE), "0.3.0");
    assert.deepEqual(await app.run(NOTES_ROWS), [], "a Release notes row");
    assert.equal(await app.run(`!!${NODES}`), false, "a node list with no rollout");
    await noDot(app, UPD);

    step("each node's version beside its system in Places' nodes table");
    if (known.length) {
      await placesTable(app);
      await app.until(PVER);
      await updates(app);
      await app.until(`!!${AVAIL}`);
    }

    step("Update interrupts threads: it asks first, with what stops and no switch; then the command, the hub always too");
    await app.run(click(AVAIL, "Update"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Update to 0.3.0?");
    assert.match(await app.run(`${CONFIRM}.querySelector('p.q').textContent`), /^The hub and \d+ machines update\.$/);
    assert.match(await app.run(`${CONFIRM}.textContent`), /Running threads|Nothing else stops\./, "what stops is not said");
    assert.equal(await app.run(`!!${CONFIRM}.querySelector('[role=switch]')`), false, "a switch in the confirmation");
    assert.deepEqual(await app.run(`[...${CONFIRM}.querySelectorAll('.pcfb button')].map((b) => b.textContent.trim())`), ["Cancel", "Update"]);
    assert.doesNotMatch(await app.run(`${CONFIRM}.textContent`), /waves/i);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`!${CONFIRM}`);
    assert.deepEqual(await sent(app), [{ name: "fleet.update_start", args: { version: "0.3.0", include_hub: true } }]);

    step("rolling: a count of nodes, no waves, Pause and Cancel");
    await app.until(`${rollState} === 'rolling'`);
    assert.equal(await app.run(rollName), "Updating to 0.3.0");
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /wave|Canary|25%|\bRest\b|0 of 0/i);
    assert.match(await app.run(value(ROLL, "Machines updated")), /^0 of \d+ machines$/);
    assert.equal(await app.run(`!!${AVAIL}`), false, "Update offered again while it rolls out");
    assert.equal(await app.run(`!!${UPD}.querySelector('[data-check]')`), false, "Check for updates during an update");

    step("Pause, then Resume: one button, and focus stays on it");
    await app.run(`(() => { const b = ${UPD}.querySelector('[data-steer]'); b.focus(); b.click(); })()`);
    await app.until(`${rollState} === 'paused'`);
    assert.equal(await app.run(rollName), "Update to 0.3.0 paused");
    await app.until(`!${UPD}.querySelector('[data-steer]').hasAttribute('aria-disabled')`);
    assert.equal(await app.run(`document.activeElement === ${UPD}.querySelector('[data-steer]') && document.activeElement.textContent.trim()`), "Resume", "focus left the button");
    step("Cancel while paused: keeping it says it stays paused");
    await app.run(click(ROLL, "Cancel"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Cancel the update to 0.3.0?");
    assert.deepEqual(await app.run(`[...${CONFIRM}.querySelectorAll('.pcfb button')].map((b) => b.textContent.trim())`), ["Keep paused", "Cancel update"]);
    await app.run(click(CONFIRM, "Keep paused"));
    await app.until(`!${CONFIRM}`);
    await app.run(`(() => { const b = ${UPD}.querySelector('[data-steer]'); b.focus(); b.click(); })()`);
    await app.until(`${rollState} === 'rolling'`);
    await app.until(`!${UPD}.querySelector('[data-steer]').hasAttribute('aria-disabled')`);
    assert.equal(await app.run(`document.activeElement === ${UPD}.querySelector('[data-steer]') && document.activeElement.textContent.trim()`), "Pause", "focus left the button");

    step("Cancel asks first, with words of its own for keeping on; then the release is on offer again");
    await app.run(click(ROLL, "Cancel"));
    await app.until(`!!${CONFIRM}`);
    assert.deepEqual(await app.run(`[...${CONFIRM}.querySelectorAll('.pcfb button')].map((b) => b.textContent.trim())`), ["Keep updating", "Cancel update"]);
    await app.run(click(CONFIRM, "Cancel update"));
    await app.until(`!${CONFIRM}`);
    await app.until(`${rollState} === 'cancelled'`);
    assert.equal(await app.run(rollName), "Update to 0.3.0 cancelled");
    await app.until(`!!${AVAIL}`);
    assert.deepEqual((await sent(app)).map((c) => c.name), ["fleet.update_start", "fleet.update_pause", "fleet.update_resume", "fleet.update_cancel"]);
    await noDot(app, UPD);
  } finally {
    await app.close();
  }
});

test("What's new while updating: the row says the version on offer, What's new leads with its notes and how its update stands, and shows the release installed once it ends", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await app.run(FEED_STAND_IN("0.2.4"));
    await app.run(`__pill.fleet.fixture({ state: "available", known: ${J(known)} })`);
    await updates(app);

    step("on offer: What's new says 0.3.0 under Running 0.2.4; no Release notes row");
    await app.until(`!!${AVAIL} && ${WN_VALUE} === '0.3.0'`);
    assert.equal(await app.run(`${RUN}.querySelector('.us-row-v').textContent`), "0.2.4");
    assert.equal(await app.run(`!!(${row(SEC("Version"), "What's new")})?.querySelector('.us-row-v [data-incoming].num')`), true, "the version is not the row's value");
    assert.deepEqual(await app.run(NOTES_ROWS), []);

    step("Update: the offer goes, the update's section has no notes row, What's new still says 0.3.0");
    await app.run(click(AVAIL, "Update"));
    await app.until(`!!${CONFIRM}`);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`!${CONFIRM} && ${rollState} === 'rolling'`);
    assert.equal(await app.run(`!!${AVAIL}`), false, "Update offered again while it rolls out");
    assert.equal(await app.run(`!!${UPD}.querySelector('[data-check]')`), false, "Check for updates during an update");
    assert.equal(await app.run(WN_VALUE), "0.3.0");
    assert.deepEqual(await app.run(NOTES_ROWS), [], "a Release notes row in the update's section");
    await noDot(app, UPD);

    step("What's new while it rolls: Release (Status Updating) over the notes, the release that runs first under Earlier updates");
    await app.run(`(() => { const b = ${WN_ROW}; b.focus(); b.click(); })()`);
    await app.until(`location.hash === '#/settings/updates/whats-new' && !!${WN_NOTES}?.querySelector('.pfn-t') && ${value(WN_REL, "Status")} === 'Updating'`, 10_000).catch(async () => assert.fail(`the page says: ${await app.run(`${WN}?.textContent`)}`));
    assert.equal(await app.run(`document.querySelector('.us-page #us-t')?.textContent`), "What's new");
    assert.equal(await app.run(`${WN_NOTES}.querySelector(':scope > h3.pfn-t').textContent.trim()`), "Calmer threads");
    assert.deepEqual(await app.run(`[...${WN_NOTES}.querySelectorAll(':scope > details.pfn-g summary .pfn-gt')].map((t) => t.textContent)`), ["Improvements & Fixes", "Under the hood"]);
    assert.deepEqual(await app.run(`[...${WN_REL}.querySelectorAll('.us-rows > li .us-row-n')].map((n) => n.textContent.trim())`), ["Version", "Released", "Status"]);
    assert.equal(await app.run(value(WN_REL, "Version")), "v0.3.0");
    // Its facts, then its notes, then the releases installed: the one that runs first, said so.
    assert.deepEqual(await app.run(WN_ORDER), ["Release", "notes", "Earlier updates"]);
    await app.until(`(${EARLIER})?.[0]?.[0] === 'v0.2.4'`, 10_000);
    assert.deepEqual(await app.run(EARLIER), [["v0.2.4", "Running"], ["v0.2.3", "December 9, 2026"]]);
    await noDot(app, WN);
    assert.doesNotMatch(await app.run(`${WN}.textContent`), /Updated to|is now installed|No release is on offer/);

    step("the hub's Updating overlay comes and goes: the notes stay readable under it");
    await app.run(`__pill.showUpdating("0.3.0")`);
    await app.until(`!!document.querySelector('.uph .uphc')`);
    await sleep(300);
    assert.equal(await app.run(`!!${WN_NOTES}?.querySelector('.pfn-t') && ${value(WN_REL, "Status")} === 'Updating'`), true, "the notes went with the overlay");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.uph')).pointerEvents`), "none", "the overlay takes the pointer");
    assert.equal(await app.run(`!${WN}.closest('[inert]')`), true, "the notes made inert under the overlay");
    const hit = await app.run(`(() => {
      const s = ${WN_NOTES}.querySelector('details.pfn-g summary');
      s.scrollIntoView({ block: 'center' });
      const r = s.getBoundingClientRect();
      return !!document.elementFromPoint(r.left + 8, r.top + r.height / 2)?.closest('details.pfn-g');
    })()`);
    assert.equal(hit, true, "the overlay covers the notes");
    await app.run(`${WN_NOTES}.querySelector('details.pfn-g summary').click()`);
    await app.until(`${WN_NOTES}.querySelector('details.pfn-g').open`);
    await app.run(`__pill.showUpdating(null)`);
    await app.until(`!document.querySelector('.uph .uphc')`);

    step("paused, then stopped: said at once, the page kept");
    await app.run(`__pill.fleet.fixture({ state: "paused", known: ${J(known)} })`);
    await app.until(`${value(WN_REL, "Status")} === 'Paused'`);
    await app.run(`__pill.fleet.fixture({ state: "halted", known: ${J(known)} })`);
    await app.until(`${value(WN_REL, "Status")} === 'Stopped'`);
    assert.equal(await app.run(`!!${WN_NOTES}?.querySelector('.pfn-t')`), true);
    await noDot(app, WN);

    step("Back: the update's progress again, the keyboard on What's new");
    await app.run(`__pill.fleet.fixture({ state: "rolling", known: ${J(known)} })`);
    await app.until(`${value(WN_REL, "Status")} === 'Updating'`);
    await app.run(`(() => { const b = ${BACK}; b.focus(); b.click(); })()`);
    await app.until(`location.hash === '#/settings/updates' && !!${ROLL}?.querySelector('[data-progress]')`, 10_000);
    await app.until(`document.activeElement === ${WN_ROW}`, 5_000).catch(async () => assert.fail(`focus is on ${await focusAt(app)}, not What's new`));

    step("installed while What's new is open: the release now running, as ever, with no Status and no dead end");
    await app.run(`${WN_ROW}.click()`);
    await app.until(`location.hash === '#/settings/updates/whats-new' && ${value(WN_REL, "Status")} === 'Updating'`, 10_000);
    // The feed is slow to answer: every frame from the update's end until its page is drawn is read. The notes stay,
    // "Running", then the feed's page of the same release takes their place: never the release before it (0.2.4), never
    // an empty page or "Loading" between.
    await app.run(`(window.__feed.current_version = '0.3.0', window.__feedWait = 700, true)`);
    await app.run(`(() => {
      window.__frames = [];
      const read = () => {
        const v = ${value(WN_REL, "Version")} ?? '', s = ${value(WN_REL, "Status")} ?? '', none = ${WN}?.querySelector('.us-none')?.textContent ?? '';
        const f = [v, s, !!${WN}?.querySelector('.upr .pfn-t'), (${EARLIER})?.[0]?.join(' ') ?? '', none].join(' | ');
        if (window.__frames.at(-1) !== f) window.__frames.push(f);
        if (!window.__framesStop) requestAnimationFrame(read);
      };
      window.__framesStop = false;
      read();
      return true;
    })()`);
    await app.run(`__pill.fleet.finish()`);
    await app.until(`!${WN}?.querySelector('[data-release-status]') && ${value(WN_REL, "Version")} === 'v0.3.0' && !${WN}?.querySelector('.upr')`, 10_000).catch(async () => assert.fail(`the page says: ${await app.run(`${WN}?.textContent`)}`));
    await sleep(100);
    await app.run(`(window.__framesStop = true, window.__feedWait = 0, true)`);
    assert.deepEqual(await app.run(`window.__frames`), [
      "v0.3.0 | Updating | true | v0.2.4 Running | ",
      "v0.3.0 | Running | true | v0.2.4 December 9, 2026 | ",
      "v0.3.0 |  | false | v0.2.4 December 9, 2026 | ",
    ]);
    assert.equal(await app.run(`${WN}.querySelector('section.upw')?.dataset.secName`), "Calmer threads");
    assert.doesNotMatch(await app.run(`${WN}.textContent`), /is now installed|No release is on offer|Updated to/);
    await noDot(app, WN);
  } finally {
    await app.close();
  }
});

test("What's new while updating: the hub's alone, a catch-up of the machines (its Status on the release that runs), a cancelled one, a release with no notes, and one ended", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await app.run(FEED_STAND_IN("0.2.4"));
    const whatsNew = async () => {
      await app.run(`(location.hash = '#/settings/updates/whats-new', true)`);
      await app.until(`document.querySelector('.us-page #us-t')?.textContent === "What's new" && !!${WN}`, 15_000);
    };

    step("the hub's alone, rolling: What's new says 0.3.0 and leads with it, Updating");
    await app.run(`__pill.fleet.fixture({ state: "rolling", scope: "hub", known: ${J(known)} })`);
    await updates(app);
    await app.until(`${rollState} === 'rolling' && ${WN_VALUE} === '0.3.0'`);
    assert.deepEqual(await app.run(NOTES_ROWS), []);
    await app.run(`${WN_ROW}.click()`);
    await app.until(`location.hash === '#/settings/updates/whats-new' && ${value(WN_REL, "Status")} === 'Updating'`, 10_000);
    await close(app);

    step("a catch-up of the machines to the release the hub runs, only fleet.status offering it: no incoming release, that release's Status");
    await app.run(`(window.__feed.current_version = '0.3.1', true)`);
    for (const [state, said] of [["available", "Available"], ["rolling", "Updating"]]) {
      await app.run(`__pill.fleet.fixture({ state: ${J(state)}, scope: "catchup", nodes: 12, away: false, liveOnly: true, known: ${J(known)} })`);
      await updates(app);
      // Nothing new for the hub: the row never names the release it runs.
      await sleep(400);
      assert.notEqual(await app.run(WN_VALUE), "0.3.1", `${state}: the release the hub runs named as new`);
      await whatsNew();
      await app.until(`${value(WN_REL, "Version")} === 'v0.3.1' && ${value(WN_REL, "Status")} === ${J(said)}`, 10_000).catch(async () => assert.fail(`${state}: the page says: ${await app.run(`${WN}?.textContent`)}`));
      assert.equal(await app.run(`!!${WN}.querySelector('.upr')`), false, `${state}: the release that runs drawn as one on offer`);
      assert.equal(await app.run(`${WN}.querySelector('section.upw')?.dataset.secName`), "Machines catch up");
      await close(app);
    }

    step("done, the catch-up still offered by fleet.status: its Status, Available");
    await app.run(`__pill.fleet.fixture({ state: "done", scope: "catchup", nodes: 12, away: false, liveOnly: true, known: ${J(known)} })`);
    await whatsNew();
    await app.until(`${value(WN_REL, "Version")} === 'v0.3.1' && ${value(WN_REL, "Status")} === 'Available'`, 10_000).catch(async () => assert.fail(`the page says: ${await app.run(`${WN}?.textContent`)}`));
    await close(app);

    step("done, nothing offered: the release installed, no Status");
    await app.run(`__pill.fleet.fixture({ state: "done", scope: "catchup", nodes: 12, away: false, known: ${J(known)} })`);
    await whatsNew();
    await app.until(`${value(WN_REL, "Version")} === 'v0.3.1'`, 10_000);
    await sleep(400);
    assert.equal(await app.run(`!!${WN}.querySelector('[data-release-status]')`), false, "a Status with nothing offered");
    await close(app);
    await app.run(`(window.__feed.current_version = '0.2.4', true)`);

    step("paused and stopped: What's new still says 0.3.0, no notes row in the update's section");
    for (const state of ["paused", "halted"]) {
      await app.run(`__pill.fleet.fixture({ state: ${J(state)}, known: ${J(known)} })`);
      await updates(app);
      await app.until(`${rollState} === ${J(state)} && ${WN_VALUE} === '0.3.0'`);
      assert.deepEqual(await app.run(NOTES_ROWS), [], state);
      await close(app);
    }

    step("cancelled: the release on offer again, What's new leads with it, Available");
    await app.run(`__pill.fleet.fixture({ state: "cancelled", known: ${J(known)} })`);
    await updates(app);
    await app.until(`${rollState} === 'cancelled' && !!${AVAIL} && ${WN_VALUE} === '0.3.0'`);
    assert.deepEqual(await app.run(NOTES_ROWS), []);
    await whatsNew();
    await app.until(`${value(WN_REL, "Status")} === 'Available'`, 10_000);
    await close(app);

    step("a release with no notes: What's new is the release that runs, and its row names nothing new");
    await app.run(`__pill.fleet.fixture({ state: "rolling", notes: "", known: ${J(known)} })`);
    await updates(app);
    await app.until(`${rollState} === 'rolling'`);
    await sleep(400);
    assert.notEqual(await app.run(WN_VALUE), "0.3.0");
    await whatsNew();
    await app.until(`${value(WN_REL, "Version")} === 'v0.2.4'`, 10_000);
    assert.equal(await app.run(`!!${WN}.querySelector('[data-release-status], .upr')`), false, "notes or a Status for a release with none");
    await close(app);

    step("done: nothing on offer, the release installed");
    await app.run(`(window.__feed.current_version = '0.3.0', true)`);
    await app.run(`__pill.fleet.fixture({ state: "done", nodes: 12, away: false })`);
    await updates(app);
    await app.until(`${rollName} === 'Updated to 0.3.0'`);
    assert.notEqual(await app.run(WN_VALUE), "0.3.0");
    await whatsNew();
    await app.until(`${value(WN_REL, "Version")} === 'v0.3.0'`, 10_000);
    assert.equal(await app.run(`!!${WN}.querySelector('[data-release-status]')`), false);
    assert.doesNotMatch(await app.run(`${WN}.textContent`), /is now installed|Updated to|·/);
  } finally {
    await app.close();
  }
});

/** Starts keeping what What's new says, frame by frame, each once as it changes: version, status, notes, first earlier. */
const RECORD = `(() => {
  window.__frames = [];
  window.__framesStop = false;
  const read = () => {
    const v = ${value(WN_REL, "Version")} ?? '', s = ${value(WN_REL, "Status")} ?? '', none = ${WN}?.querySelector('.us-none')?.textContent ?? '';
    const f = [v, s, !!${WN}?.querySelector('.upr .pfn-t'), (${EARLIER})?.[0]?.join(' ') ?? '', none].join(' | ');
    if (window.__frames.at(-1) !== f) window.__frames.push(f);
    if (!window.__framesStop) requestAnimationFrame(read);
  };
  read();
  return true;
})()`;
const FRAMES = `(window.__framesStop = true, window.__frames)`;

test("What's new as a real hub ends an update: done before the row says what runs, never Available nor the old release Running; a catch-up the row keeps too long is dropped", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await app.run(FEED_STAND_IN("0.2.4"));
    const whatsNew = async () => {
      await app.run(`(location.hash = '#/settings/updates/whats-new', true)`);
      await app.until(`document.querySelector('.us-page #us-t')?.textContent === "What's new" && !!${WN}`, 15_000);
    };
    const says = async () => `the page says: ${await app.run(`${WN}?.textContent`)}`;
    const installed = `${value(WN_REL, "Version")} === 'v0.3.0' && !${WN}?.querySelector('[data-release-status], .upr')`;

    step("watched: done, the row still on 0.2.4 with 0.3.0 on offer, the feed slow; then the row moves");
    await app.run(`__pill.fleet.fixture({ state: "rolling", rowLags: true, known: ${J(known)} })`);
    await whatsNew();
    await app.until(`${value(WN_REL, "Status")} === 'Updating' && (${EARLIER})?.[0]?.[1] === 'Running'`, 10_000);
    assert.notEqual(await app.run(`__pill.whatsNew.seen().local`), "0.3.0", "marked read before it is installed");
    await app.run(`(window.__feed.current_version = '0.3.0', window.__feedWait = 700, true)`);
    await app.run(RECORD);
    await app.run(`__pill.fleet.finish()`);
    await app.until(installed, 10_000).catch(async () => assert.fail(await says()));
    // The version it runs is read from the feed: marked read though the row has not moved.
    await app.until(`__pill.whatsNew.seen().local === '0.3.0'`, 5_000);
    await app.run(`__pill.fleet.finish()`);
    // Through the feed's next read too (the row's version moved): the page stays, never "Loading".
    await sleep(1_200);
    assert.deepEqual(await app.run(FRAMES), [
      "v0.3.0 | Updating | true | v0.2.4 Running | ",
      "v0.3.0 | Updating | true | v0.2.4 December 9, 2026 | ",
      "v0.3.0 |  | false | v0.2.4 December 9, 2026 | ",
    ]);
    await close(app);

    step("opened in that window: no status until the feed says, then the release installed");
    await app.run(`__pill.fleet.fixture({ state: "rolling", rowLags: true, known: ${J(known)} })`);
    await app.run(`__pill.fleet.finish()`);
    await app.run(RECORD);
    await whatsNew();
    await app.until(installed, 10_000).catch(async () => assert.fail(await says()));
    const cold = await app.run(FRAMES);
    assert.ok(cold.every((f) => !/Available|v0\.2\.4 Running/.test(f)), J(cold));
    await close(app);

    step("the hub skipped its own update: the feed still says 0.2.4, so 0.3.0 is Available and 0.2.4 Running");
    await app.run(`(window.__feed.current_version = '0.2.4', window.__feedWait = 0, true)`);
    await app.run(`__pill.fleet.fixture({ state: "rolling", rowLags: true, hubSkipped: "no_watchdog", known: ${J(known)} })`);
    await whatsNew();
    await app.until(`${value(WN_REL, "Status")} === 'Updating'`, 10_000);
    await app.run(`__pill.fleet.finish()`);
    await app.until(`${value(WN_REL, "Status")} === 'Available' && (${EARLIER})?.[0]?.join(' ') === 'v0.2.4 Running'`, 10_000).catch(async () => assert.fail(await says()));
    await close(app);

    step("a catch-up of the machines ended, the row keeping it, fleet.status with none: no Status, never Available");
    await app.run(`(window.__feed.current_version = '0.3.1', true)`);
    await app.run(`__pill.fleet.fixture({ state: "rolling", scope: "catchup", nodes: 12, away: false, stale: true, known: ${J(known)} })`);
    await whatsNew();
    await app.until(`${value(WN_REL, "Version")} === 'v0.3.1' && ${value(WN_REL, "Status")} === 'Updating'`, 10_000).catch(async () => assert.fail(await says()));
    await app.run(RECORD);
    await app.run(`__pill.fleet.finish()`);
    await app.until(`!${WN}?.querySelector('[data-release-status]')`, 10_000).catch(async () => assert.fail(await says()));
    await sleep(400);
    const caught = await app.run(FRAMES);
    assert.ok(caught.every((f) => f.startsWith("v0.3.1 | ") && !/Available|Loading/.test(f)) && caught.at(-1).startsWith("v0.3.1 |  | "), J(caught));
    await close(app);

    step("fleet.status counts no machine behind while they restart to take it: the update under way keeps its Status; with none under way it is offered no more");
    for (const [state, said] of [["rolling", "Updating"], ["paused", "Paused"], ["available", ""]]) {
      await app.run(`__pill.fleet.fixture({ state: ${J(state)}, scope: "catchup", nodes: 12, away: false, liveNone: true, known: ${J(known)} })`);
      const reads = await app.run(`__pill.fleet.reads()`);
      await whatsNew();
      await app.until(`${value(WN_REL, "Version")} === 'v0.3.1' && __pill.fleet.reads() > ${reads}`, 10_000).catch(async () => assert.fail(await says()));
      await sleep(400);
      assert.equal(await app.run(`${value(WN_REL, "Status")} ?? ''`), said, `${state}: ${await says()}`);
      await close(app);
    }
    await whatsNew();
    await noDot(app, WN);
  } finally {
    await app.close();
  }
});

test("a rollout node by node: queued offline, failed with why, not updated with why; halted with the breaker's reason", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24 })`);
    await updates(app);
    await app.until(`(${NODE_ROWS})?.length === 24`);
    const list = await app.run(NODE_ROWS);
    const states = list.map((n) => n.state);
    // Under way with no stage said (an older node): by its state, finer than "Updating"; its filter is still "Updating".
    for (const want of ["Update queued (offline)", "Failed", "Downloading & verifying", "Restarting", "Updated", "Waiting", "Not updated"]) assert.ok(states.includes(want), `no ${want}: ${J(states)}`);
    assert.ok(!states.includes("Finishes on its version"), J(states));
    // What needs a look comes first, with why beside it.
    assert.equal(states[0], "Failed");
    assert.equal(list[0].reason, "Download failed");
    // A machine left out says why: on the other track, or a sandbox's.
    const skipped = list.filter((n) => n.state === "Not updated").map((n) => `${n.state} | ${n.reason}`);
    assert.deepEqual([...new Set(skipped)].sort(), ["Not updated | New sandboxes start updated", "Not updated | On another release track"]);
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /wave/i, "the waves on screen");
    assert.match(await app.run(value(ROLL, "Machines updated")), /^\d+ of 21 machines$/);
    assert.match(await app.run(line(ROLL, "Machines updated")), /queued offline/);
    // One bar for the whole update, above the rows, in percent; what it counts said to those who hear it.
    const bar = `${ROLL}.querySelector('.upg [role=progressbar][aria-label="Update progress"]')`;
    assert.equal(await app.run(`${bar}.getAttribute('aria-valuemax')`), "100");
    assert.match(await app.run(`${bar}.getAttribute('aria-valuetext')`), /^\d+%, \d+ of 21 machines updated$/);
    assert.equal(await app.run(`!!(${row(ROLL, "Machines updated")})?.querySelector('[role=progressbar]')`), false, "a bar squeezing the count");
    // The steps: Machines under way, then the hub, then done.
    assert.deepEqual(await app.run(`[...${ROLL}.querySelectorAll('.upst > li')].map((li) => [li.dataset.step, li.dataset.state])`), [["machines", "active"], ["hub", "next"], ["done", "next"]]);
    assert.match(await app.run(value(ROLL, "Elapsed")), /^\d+:\d\d$/);
    // Heard from 10 s ago: nothing more said, no row of its own.
    assert.equal(await app.run(`!!(${row(ROLL, "Last heard")})`), false, "a Last heard row");
    assert.equal(await app.run(`(${line(ROLL, "Elapsed")}) ?? ''`), "");

    step("filtered by state");
    const sel = `${NODES}.querySelector('.upf select')`;
    assert.match(await app.run(`[...${sel}.options].map((o) => o.textContent).join('|')`), /^All \(24\)\|Failed \(1\)\|/);
    await app.run(`(() => { const s = ${sel}; s.value = 'queued_offline'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.until(`(() => { const l = ${NODE_ROWS}; return !!l?.length && l.every((n) => n.state === 'Update queued (offline)'); })()`);
    assert.match(await app.run(`${NODES}.querySelector('.us-sec-note')?.textContent ?? ''`), /^\d+ of 24$/);
    await noDot(app, UPD);
    await app.run(`__pill.fleet.clear()`);

    step("halted: why the breaker stopped it, and Resume, no Pause");
    await app.run(`__pill.fleet.fixture({ state: "halted", nodes: 24 })`);
    await app.until(`${rollState} === 'halted'`);
    assert.equal(await app.run(rollName), "Update to 0.3.0 stopped");
    assert.equal(await app.run(value(ROLL, "Reason")), "Too many machines failed");
    assert.equal(await app.run(`!!(${button(ROLL, "Pause")})`), false);
    await app.run(click(ROLL, "Resume"));
    await app.until(`${rollState} === 'rolling'`);
    assert.deepEqual(await sent(app), [{ name: "fleet.update_resume", args: {} }]);
  } finally {
    await app.close();
  }
});

test("a large fleet is capped at 300 rows; the node list is read every 1.5 s only while a rollout moves", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 412 })`);
    await updates(app);
    await app.until(`(${NODE_ROWS})?.length === 300`, 15_000);
    assert.equal(await app.run(`${NODES}.querySelector('.us-sec-note').textContent`), "300 of 412");

    step("rolling and on screen: read again and again");
    const a = await app.run(`__pill.fleet.reads()`);
    await sleep(7_000);
    const b = await app.run(`__pill.fleet.reads()`);
    // Every 1.5 s while it rolls.
    assert.ok(b - a >= 4, `read ${b - a} times in 7 s while rolling`);

    step("done: read once more for the new state, then not again");
    await app.run(`__pill.fleet.finish()`);
    // Named once, as its section's name (the owner's delta 5), with what still needs a look: the nodes that were away.
    await app.until(`${rollState} === 'done' && /queued offline/.test(${line(ROLL, "Machines updated")} ?? '')`);
    assert.equal(await app.run(rollName), "Updated to 0.3.0");
    assert.equal(await updatedTo(app), 1, "Updated to said more than once");
    assert.equal(await app.run(`!!${NODES}`), true, "the nodes that were away are not listed");
    await sleep(500);
    const c = await app.run(`__pill.fleet.reads()`);
    await sleep(7_000);
    assert.equal(await app.run(`__pill.fleet.reads()`), c, "read while nothing moves");

    step("paused, but Settings left: not read either");
    await app.run(`__pill.fleet.fixture({ state: "paused", nodes: 12 })`);
    await close(app);
    const d = await app.run(`__pill.fleet.reads()`);
    await sleep(7_000);
    assert.equal(await app.run(`__pill.fleet.reads()`), d, "read with Updates closed");
  } finally {
    await app.close();
  }
});

test("reads of the fleet that answer out of order: an older answer, or an older failure, never replaces a newer one", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // Stopped by the breaker: nothing polls, so what a late answer leaves on screen stays there.
    const put = (opts) => app.run(`__pill.fleet.fixture({ state: "halted", away: false, ...${J(opts)} })`);
    const held = () => app.run(`__pill.fleet.held()`);
    const machines = `((${NODE_ROWS})?.length ?? 0)`;
    const shows = async (n, why) => {
      // What an answer changes is drawn within a frame or two: long enough for a wrong one to show.
      await sleep(300);
      assert.equal(await app.run(machines), n, why);
      assert.doesNotMatch(await app.run(`${UPD}.textContent`), /Couldn't load the machines/, why);
    };
    await put({ nodes: 4 });
    await updates(app);
    await app.until(`${machines} === 4`);

    step("a read held back, then the update moves a wave and the next read answers at once: 5 machines");
    await put({ nodes: 3, wave: 2, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await put({ nodes: 5, wave: 3 });
    await app.until(`${machines} === 5`);

    step("the older read answers last, with 3: dropped");
    assert.ok((await held()) > 0, "no older read was still out");
    await app.run(`__pill.fleet.answer()`);
    await shows(5, "an older answer replaced a newer one");

    step("an older read fails last: nothing said of it");
    await put({ nodes: 3, wave: 1, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await put({ nodes: 6, wave: 2 });
    await app.until(`${machines} === 6`);
    assert.ok((await held()) > 0, "no older read was still out");
    await app.run(`__pill.fleet.answer(undefined, true)`);
    await shows(6, "an older failure was said over a newer answer");

    step("in order, each answer is shown as it comes, with a newer read still out: a slow hub is not left unread");
    await put({ nodes: 7, wave: 3, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    const first = await held();
    await put({ nodes: 8, wave: 1, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > ${first})`);
    await app.run(`__pill.fleet.answer(${first})`);
    await app.until(`${machines} === 7`);
    assert.ok((await held()) > 0, "the newer read is not out");
    await app.run(`__pill.fleet.answer()`);
    await app.until(`${machines} === 8`);
    await shows(8, "the newest answer is not the one shown");
  } finally {
    await app.close();
  }
});

const LOST = "Couldn't load the machines";
const machinesShown = `((${NODE_ROWS})?.length ?? 0)`;
const heldReads = (app) => app.run(`__pill.fleet.held()`);
const saysLost = `${UPD}.textContent.includes(${J(LOST)})`;

test("an older answer never clears a newer read's failure, but is shown; the next newer answer clears it, with a newer read still out", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // Stopped by the breaker: nothing polls, so what a late answer leaves on screen stays there.
    const put = (opts) => app.run(`__pill.fleet.fixture({ state: "halted", away: false, ...${J(opts)} })`);
    await put({ nodes: 4 });
    await updates(app);
    await app.until(`${machinesShown} === 4`);

    step("a read held back, then the update moves a wave and the newer read fails: said, the last list kept");
    await put({ nodes: 3, wave: 2, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await put({ nodes: 5, wave: 3, failStatus: true });
    await app.until(saysLost);
    assert.equal(await app.run(machinesShown), 4);

    step("the older read answers last: newer than the list shown, so taken, the failure still said");
    assert.ok((await heldReads(app)) > 0, "no older read was still out");
    await app.run(`__pill.fleet.answer()`);
    await app.until(`${machinesShown} === 3`);
    await sleep(300);
    assert.equal(await app.run(saysLost), true, "an older answer cleared a newer failure");
    assert.equal(await app.run(machinesShown), 3, "a good answer was dropped for a newer failure");

    step("a newer read answers, with one newer still out: shown, and the failure gone");
    await put({ nodes: 6, wave: 1, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    const first = await heldReads(app);
    await put({ nodes: 7, wave: 2, holdStatus: true });
    await app.until(`__pill.fleet.held().then((n) => n > ${first})`);
    await app.run(`__pill.fleet.answer(${first})`);
    await app.until(`${machinesShown} === 6 && !${saysLost}`);
    assert.ok((await heldReads(app)) > 0, "the newer read is not out");
    await app.run(`__pill.fleet.answer()`);
    await app.until(`${machinesShown} === 7 && !${saysLost}`);
  } finally {
    await app.close();
  }
});

test("Updates left with a read or a look out: Places has the versions it answers with, the page left reads nothing more, and one opened after reads for itself", async (t) => {
  const app = await openApp({ signal: t.signal });
  const TRACK = `!!${UPD}?.querySelector('[data-row=track]')`;
  const toasted = `[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes('Up to date'))`;
  try {
    await app.run(`__pill.fleet.fixture({ state: "none", redpill: true, holdStatus: true, checkMs: 3000 })`);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await app.run(`__pill.fleet.answer()`);
    await app.until(TRACK);

    step("left for Places with a read out: the versions it answers with are kept for Places");
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await close(app);
    await app.run(`__pill.fleet.fixture({ state: "none", redpill: true, holdStatus: true, checkMs: 3000, away: false, known: ${J(known)} })`);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await placesTable(app);
    assert.equal(await app.run(PVER), false, "a version was shown before the read was answered");
    await app.run(`__pill.fleet.answer()`);
    await app.until(PVER);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await app.run(`__pill.fleet.answer()`);
    await app.until(TRACK);
    await placesTable(app);
    await app.until(PVER);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await app.run(`__pill.fleet.answer()`);
    await app.until(TRACK);

    // Home meanwhile, not Updates again: a page that is open reads each time its row is told, so only with none open is
    // a read surely the left page's.
    step("Check for updates, then away while the look is out: once it answers, the page left asks for no read");
    await app.run(click(UPD, "Check for updates"));
    await app.until(`__pill.fleet.sent().some((s) => s.name === 'fleet.check')`);
    await close(app);
    const before = await app.run(`__pill.fleet.reads()`);
    assert.equal(await app.run(toasted), false, "the look answered before the page was left");
    await app.until(toasted, 10_000);
    await sleep(300);
    assert.equal(await app.run(`__pill.fleet.reads()`), before, "a page already left read the status");

    step("and back: the page open now reads for itself, and its answer is shown");
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    assert.equal(await app.run(TRACK), false, "the track shown before the read was answered");
    await app.run(`__pill.fleet.answer()`);
    await app.until(TRACK);
  } finally {
    await app.close();
  }
});

/** What the row Updates says on the list of Settings: drawn there at a phone's width alone. */
const LISTED = `[...document.querySelectorAll('.us-root .us-row')].find((r) => /^Updates/.test(r.textContent.trim()))?.querySelector('.us-row-v')?.textContent.trim()`;
/** Leaves Updates for the list of Settings, whose row then says `words`. */
async function toList(app, words) {
  await app.run(`(location.hash = '#/settings', true)`);
  await app.until(`!${UPD} && !!${LISTED}`, 15_000);
  assert.equal(await app.run(LISTED), words);
}
const LOOK_FAILED = `[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes("Couldn't check for updates"))`;
/** Answers the oldest `n` reads held back (all, left out), and gives what they say time to be drawn. */
async function answered(app, n) {
  assert.ok((await heldReads(app)) > 0, "no read was out");
  await app.run(`__pill.fleet.answer(${n ?? ""})`);
  await sleep(300);
}
/** Updates open with its first read answered (nothing wrong), then a look that fails after `checkMs` under way. */
async function lookUnderWay(app, checkMs = 4000) {
  const put = () => app.run(`__pill.fleet.fixture({ state: "none", away: false, redpill: true, holdStatus: true, check: "failed", checkMs: ${checkMs} })`);
  await put();
  await updates(app);
  await app.until(`__pill.fleet.held().then((n) => n > 0)`);
  await answered(app);
  await app.until(`!!${UPD}?.querySelector('[data-row=track]')`);
  assert.equal(await heldReads(app), 0, "a read was out before the look");
  await app.run(click(UPD, "Check for updates"));
  await app.until(`__pill.fleet.sent().some((s) => s.name === 'fleet.check')`);
  return put;
}

test("a read begun during a look that fails, its page left, answers after the look: the list of Settings still says it failed", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const put = await lookUnderWay(app);
    step("the row is told again while the look is out: the open page reads, from before the look said anything");
    await put();
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await toList(app, "Up to date");
    assert.equal(await app.run(LOOK_FAILED), false, "the look answered before the page was left");
    await app.until(LOOK_FAILED, 10_000);
    await app.until(`${LISTED} === "Couldn't check"`);

    step("then the read answers");
    await answered(app);
    assert.equal(await app.run(LISTED), "Couldn't check", "a read older than the look's answer replaced it");
  } finally {
    await app.close();
  }
});

test("the same with Updates opened again during the look: that page's read never replaces what the look said", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await lookUnderWay(app);
    step("left and opened again while the look is out: the page now open has asked for no look, and reads");
    await toList(app, "Up to date");
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await toList(app, "Up to date");
    assert.equal(await app.run(LOOK_FAILED), false, "the look answered before the page was left");
    await app.until(LOOK_FAILED, 10_000);
    await app.until(`${LISTED} === "Couldn't check"`);

    step("then the read answers");
    await answered(app);
    assert.equal(await app.run(LISTED), "Couldn't check", "a read older than the look's answer replaced it");
  } finally {
    await app.close();
  }
});

test("a page left with a read out, then a look on a later visit: the late read never replaces what that look said", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "none", away: false, redpill: true, holdStatus: true, check: "failed" })`);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await toList(app, "Up to date");
    const late = await heldReads(app);

    step("opened again, and a look that fails");
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > ${late}) && !!${button(UPD, "Check for updates")}`);
    await app.run(click(UPD, "Check for updates"));
    await app.until(LOOK_FAILED, 10_000);
    await toList(app, "Couldn't check");

    step("the first visit's read answers last");
    await answered(app, late);
    assert.equal(await app.run(LISTED), "Couldn't check", "a read from before the look replaced what it said");
  } finally {
    await app.close();
  }
});

test("a page left with a read out and no look since: the list of Settings takes how the hub's last look went from it", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    // `raw`: the hub's own last look failed.
    for (const [raw, was, now] of [[true, "Up to date", "Couldn't check"], [false, "Couldn't check", "Up to date"]]) {
      step(`left saying "${was}", then the read says "${now}"`);
      await app.run(`__pill.fleet.fixture({ state: "none", away: false, raw: ${raw}, holdStatus: true })`);
      await updates(app);
      await app.until(`__pill.fleet.held().then((n) => n > 0)`);
      await toList(app, was);
      await answered(app);
      assert.equal(await app.run(LISTED), now, "what the left page's read said was not kept");
    }
  } finally {
    await app.close();
  }
});

test("Updates opened while the line is down: the machines are read once it is back, with nothing polling", async (t) => {
  const app = await openApp({ restartable: true, signal: t.signal });
  const lineUp = `(() => { const s = __pill.the().status; return s.line === 'open' && s.caughtUp && s.sync.phase === 'ready'; })()`;
  try {
    await app.run(`__pill.fleet.fixture({ state: "halted", away: false, nodes: 4 })`);
    await updates(app);
    await app.until(`${machinesShown} === 4 && ${lineUp}`, 30_000);
    await close(app);

    step("the hub goes away, and Updates is opened: its read fails, and nothing is said of it");
    const r = await fetch(`http://127.0.0.1:${app.port}/__demo/update`, { method: "POST", body: J({ hold_ms: 10_000 }) });
    assert.ok(r.ok, `the hub did not go: ${r.status}`);
    await app.until(`__pill.the().status.line !== 'open' && __pill.the().status.sync.phase !== 'ready'`);
    await app.run(`__pill.fleet.fixture({ state: "halted", away: false, nodes: 4, holdStatus: true })`);
    await updates(app);
    await app.until(`__pill.fleet.held().then((n) => n > 0)`);
    await app.run(`__pill.fleet.answer(undefined, true)`);
    await sleep(1_000);
    assert.equal(await app.run(`__pill.the().status.line !== 'open'`), true, "the hub was back before the read failed");
    assert.equal(await heldReads(app), 0, "read again with the line down");
    assert.equal(await app.run(machinesShown), 0);
    assert.equal(await app.run(saysLost), false, "the line down was said as a failure");

    step("the line back: read again, and the machines are there");
    await app.until(`__pill.fleet.held().then((n) => n > 0)`, 45_000);
    await app.run(`__pill.fleet.answer()`);
    await app.until(`${machinesShown} === 4`);
    assert.equal(await app.run(`${rollState}`), "halted");
  } finally {
    await app.close();
  }
});

test("why in fixed words: each code, one this app does not know, a version as released, a refusal only as a sentence", async () => {
  const W = await load("fleet/words");
  assert.equal(W.failure("fetch_failed"), "Download failed");
  assert.equal(W.failure("desktop_managed"), "Updates with the desktop app");
  assert.equal(W.failure("no_watchdog"), "Updates by hand");
  assert.equal(W.failure("different_channel"), "On another release track");
  assert.equal(W.failure("sandbox"), "New sandboxes start updated");
  assert.equal(W.failure("no_ack"), "Machine didn't respond");
  assert.equal(W.failure("stalled"), "Update stalled");
  assert.equal(W.failure("cosmic_ray"), "", "a code from a newer hub says nothing more than its state");
  assert.equal(W.failure(undefined), "");
  for (const code of Object.keys(W.FAILURE)) assert.doesNotMatch(W.FAILURE[code], /[_:`"]|\bcode\b/, code);
  assert.equal(W.plainVersion("0.3.0"), "0.3.0");
  assert.equal(W.plainVersion("v0.3.0+g1a2b3c4"), "0.3.0");
  assert.equal(W.plainVersion("0.2.4-3-g1a2b3c4"), "0.2.4");
  assert.equal(W.plainVersion("0.2.4-g1a2b3c4d-dirty"), "0.2.4");
  assert.equal(W.plainVersion('"0.3.0"'), "0.3.0");
  assert.equal(W.plainVersion("1.12.0-rc.2"), "1.12.0-rc.2");
  assert.equal(W.plainVersion(null), "");
  assert.equal(W.refusal("a rollout of 0.3.0 is under way: cancel it first", "Not started"), "A rollout of 0.3.0 is under way: cancel it first");
  assert.equal(W.refusal("no update is available: name a `version`", "Not started"), "Not started");
  assert.equal(W.refusal("the new hub says it is \"0.3.0\", not 0.3.1", "Not started"), "Not started");
  assert.equal(W.refusal("error sending request for url (https://releases.pill.dev)", "Not started"), "Not started");
  assert.equal(W.refusal("upd-01JDFLT-nod_01JDFLT failed", "Not started"), "Not started");
  assert.equal(W.refusal("", "Not paused"), "Not paused");
});

test("the Redpill track: hidden unless the hub offers it, shown when it does, and always a way back from Redpill", async (t) => {
  const app = await openApp({ signal: t.signal });
  const TRACK = `${UPD}?.querySelector('[data-row=track]')`;
  // The track is the system's own select (Delta 5; ruling 41): picked as a person picks it, by its option's words.
  const track = `(() => { const r = ${TRACK}; const s = r?.querySelector('select'); return r && { checked: s?.selectedOptions[0]?.textContent, said: r.querySelector('.us-row-s')?.textContent, disabled: !!s?.disabled }; })()`;
  const choose = (name) => `(() => { const s = ${TRACK}.querySelector('select'); s.value = [...s.options].find((o) => o.textContent === ${J(name)}).value; s.dispatchEvent(new Event('change', { bubbles: true })); return s; })()`;
  const pick = (name) => app.run(choose(name));
  const saved = () => rows(app.hub, "workspace")[0]?.release_channel ?? "stable";
  // Updates opened afresh, `fleet.status` read from the stand-in (each opening reads it once).
  const reopen = async () => {
    if (await app.run(`!!${UPD}`)) await close(app);
    const before = await app.run(`__pill.fleet.reads()`);
    await updates(app);
    await app.until(`!!${UPD} && __pill.fleet.reads() > ${before}`, 15_000);
    await sleep(300);
  };
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);

    step("the real hub, started without PILL_HUB_REDPILL, says the track is not offered");
    const real = JSON.parse(execFileSync(HUB, ["read", "fleet.status", "{}", "--data", app.hub]).toString());
    assert.equal((real.result ?? real.output ?? real).redpill_enabled, false, J(real));

    step("a hub that does not offer it (redpill_enabled absent), on Stable: no track row and no word of Redpill");
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    await reopen();
    assert.equal(saved(), "stable");
    assert.equal(await app.run(`!!${TRACK}`), false, "the track row on a hub that does not offer Redpill");
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /Redpill|Release track/);

    step("the way back: the workspace put on Redpill elsewhere (the command line), the row is shown at once to leave it");
    execFileSync(HUB, ["cmd", "workspace.set_release_channel", J({ release_channel: "redpill" }), "--data", app.hub]);
    await app.until(`(${track})?.checked === 'Redpill'`, 15_000);
    assert.deepEqual(await app.run(track), { checked: "Redpill", said: "Internal builds, ahead of Stable", disabled: false });
    step("back to Stable from the keyboard: kept by the hub, the row goes once it has, and focus lands on What's new, not the page");
    assert.equal(await app.run(`(() => { ${TRACK}.querySelector('select').focus(); const s = ${choose("Stable")}; return document.activeElement === s; })()`), true, "the track's select not focused");
    await app.until(`!${TRACK}`, 15_000);
    assert.equal(await app.run(`!!${UPD}`), true, "the page Updates went with the row");
    const onWhatsNew = `document.activeElement !== document.body && document.activeElement?.getAttribute('data-detail-key') === 'whats-new' && !!document.activeElement.closest('.us-col[aria-label="Updates"]')`;
    await app.until(onWhatsNew, 5_000).catch(async (e) => {
      throw new Error(`focus is on ${await focusAt(app)}, not What's new: ${e.message}`);
    });
    assert.equal(saved(), "stable");
    assert.equal(await app.run(`!!${UPD}.querySelector('.why')?.textContent`), false, "the hub refused the track");
    await sleep(500);
    assert.equal(await app.run(`!!${TRACK}`), false, "the row came back on Stable");

    step("a hub that offers it (PILL_HUB_REDPILL=1): the row on Stable, and the track switches both ways");
    await app.run(`__pill.fleet.fixture({ state: "none", redpill: true })`);
    await reopen();
    await app.until(`!!${TRACK}`, 10_000);
    assert.deepEqual(await app.run(track), { checked: "Stable", said: "Public releases", disabled: false });
    await pick("Redpill");
    await app.until(`(${track})?.checked === 'Redpill' && !(${track}).disabled`, 10_000);
    await sleep(800);
    {
      // Not held: what the page said (its refusal line, a toast) and what the hub keeps, for the report.
      const held = await app.run(track);
      if (held?.checked !== "Redpill") {
        const said = await app.run(`({ why: document.querySelector('.us-page .why')?.textContent ?? null, toast: [...document.querySelectorAll('.u-toast-item .u-toast-t')].map((t) => t.textContent).join(' | ') })`);
        assert.fail(`Redpill not held once the hub answered: ${J(held)} ${J(said)} saved ${saved()}`);
      }
    }
    assert.equal(saved(), "redpill");
    await pick("Stable");
    await app.until(`(${track})?.checked === 'Stable' && !(${track}).disabled`, 10_000);
    await sleep(800);
    assert.deepEqual(await app.run(track), { checked: "Stable", said: "Public releases", disabled: false }, "the row stays while the hub offers Redpill");
    assert.equal(saved(), "stable");

    step("during an update the track is a plain row that says why it can't change");
    await app.run(`__pill.fleet.fixture({ state: "rolling", redpill: true })`);
    await app.until(`(${track})?.disabled === true`, 10_000);
    assert.equal((await app.run(track)).said, "Can't be changed during an update.");

    step("the hub stops offering it, the workspace on Stable: the row is gone again");
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    await reopen();
    assert.equal(await app.run(`!!${TRACK}`), false);
    await app.run(`__pill.fleet.clear()`);
  } finally {
    await app.close();
  }
});

test("Check for updates: the hub looks now, once however many clicks, says what it found and keeps focus", async (t) => {
  const app = await openApp({ signal: t.signal });
  const running = () => app.run(`${RUN}?.textContent ?? ''`);
  const looked = `${RUN}?.querySelector('[data-check-state]')?.textContent`;
  const checks = async () => (await sent(app)).filter((c) => c.name === "fleet.check").length;
  try {
    step("nothing new: Up to date under Running, and the button under the rows");
    await app.run(`__pill.fleet.fixture({ state: "none", check: "none", checkMs: 400 })`);
    await updates(app);
    await app.until(`${RUN}?.textContent === "RunningUp to date0.2.4"`);
    assert.equal(await app.run(`${RUN}.querySelector('[role=status]').textContent`), "Up to date");
    assert.equal(await app.run(`!!${SEC("Version")}.querySelector('.us-acts [data-check]')`), true);

    step("clicked three times: Checking while it looks, focus kept, one look");
    await app.run(`(() => { const b = ${UPD}.querySelector('[data-check]'); b.focus(); b.click(); b.click(); b.click(); })()`);
    await app.until(`${UPD}.querySelector('[data-check]').getAttribute('aria-disabled') === 'true'`);
    assert.equal(await app.run(looked), "Checking");
    await onCheck(app);
    await app.until(`!${UPD}.querySelector('[data-check]').hasAttribute('aria-disabled')`);
    assert.equal(await running(), "RunningUp to date0.2.4");
    assert.equal(await checks(), 1);
    await close(app);

    step("the look fails: said so, never Up to date");
    await app.run(`__pill.fleet.fixture({ state: "none", check: "failed", checkMs: 50 })`);
    await updates(app);
    await app.until(`!!${UPD}?.querySelector('[data-check]')`);
    await app.run(`${UPD}.querySelector('[data-check]').click()`);
    await app.until(`${looked} === "Couldn't check for updates"`);
    await close(app);

    step("the hub refuses: the same words, never its own");
    await app.run(`__pill.fleet.fixture({ state: "none", check: "refused", checkMs: 50 })`);
    await updates(app);
    await app.until(`!!${UPD}?.querySelector('[data-check]')`);
    await app.run(`${UPD}.querySelector('[data-check]').click()`);
    await app.until(`${looked} === "Couldn't check for updates"`);
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /not allowed/);
    await close(app);

    step("a release found: its section and Update below, said aloud, focus kept on the button that is still there");
    await app.run(`__pill.fleet.fixture({ state: "none", check: "found", checkMs: 50 })`);
    await updates(app);
    await app.until(`!!${UPD}?.querySelector('[data-check]')`);
    // The live region is the same node before and after: one added with its words is not read out.
    await app.run(`(() => { ${RUN}.querySelector('[role=status]').dataset.mark = "1"; const b = ${UPD}.querySelector('[data-check]'); b.focus(); b.click(); })()`);
    await app.until(`!!${AVAIL}`);
    await app.until(`${RUN}.querySelector('[role=status]')?.textContent === "Update available: 0.3.0"`);
    assert.equal(await app.run(`${RUN}.querySelector('[role=status]').dataset.mark`), "1", "the live region was made again");
    // Said to those who hear the page; on screen the release's own section says it.
    assert.equal(await app.run(`!!${RUN}.querySelector('[role=status] .sr')`), true);
    await onCheck(app);
    assert.ok(await app.run(`!!(${button(AVAIL, "Update")})`));
    await close(app);

    step("a release already offered: Check for updates still there above it, and a look that finds nothing newer says nothing");
    await app.run(`__pill.fleet.fixture({ state: "available", check: "none", checkMs: 50 })`);
    await updates(app);
    await app.until(`!!${AVAIL} && !!${UPD}.querySelector('[data-check]')`);
    await app.run(`(() => { const b = ${UPD}.querySelector('[data-check]'); b.focus(); b.click(); })()`);
    await app.until(`!${UPD}.querySelector('[data-check]').hasAttribute('aria-disabled')`);
    assert.equal(await app.run(`${RUN}.querySelector('[role=status]').textContent`), "");
    await onCheck(app);
    assert.equal(await app.run(`!!${AVAIL}`), true);
    await close(app);

    step("a release offered and the look asked for fails: said so beside it");
    await app.run(`__pill.fleet.fixture({ state: "available", check: "failed", checkMs: 50 })`);
    await updates(app);
    await app.until(`!!${AVAIL} && !!${UPD}.querySelector('[data-check]')`);
    assert.equal(await app.run(`${RUN}.querySelector('[role=status]').textContent`), "");
    await app.run(`${UPD}.querySelector('[data-check]').click()`);
    await app.until(`${looked} === "Couldn't check for updates"`);
    assert.equal(await app.run(`!!${AVAIL}`), true, "what was found stays offered");
    await close(app);

    step("during a rollout: no Check for updates");
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await updates(app);
    await app.until(`!!${UPD}?.querySelector('[data-row=rollout]')`);
    assert.equal(await app.run(`!!${UPD}.querySelector('[data-check]')`), false);
    await close(app);
  } finally {
    await app.close();
  }
});

test("never a hub's or a node's own words on screen: no address, OS error, order id, quoted version or build commit", async (t) => {
  const app = await openApp({ signal: t.signal });
  const LEAKS = [/:\/\//, /os error/i, /upd-/, /nod_/, /"/, /\+g[0-9a-f]/, /-g[0-9a-f]{7}/, /refused/i, /exited/, /cosmic/i, /repainting/i, /error sending/i, /permission denied/i, /\/var\//];
  const clean = async (where) => {
    const text = await app.run(`${UPD}.textContent`);
    for (const bad of LEAKS) assert.doesNotMatch(text, bad, `${where}: ${text.slice(0, 400)}`);
  };
  try {
    step("rolling: each failed node says why in fixed words, versions as released, a newer state and a nameless node read plainly");
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24, raw: true })`);
    await updates(app);
    await app.until(`(${NODE_ROWS})?.length === 24`);
    await clean("rolling");
    // During an update: the version as released and nothing under it, no Check for updates.
    assert.equal(await app.run(`${RUN}.textContent`), "Running0.2.4");
    assert.equal(await app.run(`!!${UPD}.querySelector('[data-check]')`), false);
    const list = await app.run(NODE_ROWS);
    // Each reason in fixed words: the failed node's, and the left-out ones' (a sandbox's, one on the other track).
    assert.deepEqual([...new Set(list.map((n) => n.reason).filter(Boolean))].sort(), ["Download failed", "New sandboxes start updated", "On another release track"]);
    const odd = list.filter((n) => n.name === "Machine");
    assert.deepEqual(odd.map((n) => [n.name, n.state, n.reason]), [["Machine", "Updating", ""]]);
    assert.ok(list.every((n) => n.version === "0.2.4" || n.version === "0.3.0"), J(list.map((n) => n.version)));
    await close(app);

    step("halted: the code's words, never the hub's");
    await app.run(`__pill.fleet.fixture({ state: "halted", nodes: 24, raw: true })`);
    await updates(app);
    await app.until(`${rollState} === 'halted'`);
    await app.until(`(${NODE_ROWS})?.length === 24`);
    assert.equal(await app.run(value(ROLL, "Reason")), "Too many machines failed");
    assert.ok((await app.run(NODE_ROWS)).map((n) => n.reason).includes("New version didn't start"));
    await clean("halted");
    await close(app);

    step("nothing new, but the hub's last look failed: said so, never Up to date");
    await app.run(`__pill.fleet.fixture({ state: "none", raw: true })`);
    await updates(app);
    await app.until(`${RUN}?.textContent === "RunningCouldn't check for updates0.2.4"`);
    assert.equal(await app.run(`!!${UPD}.querySelector('[data-check]')`), true);
    await clean("none");
    await close(app);

    step("the Updating overlay sits over Settings");
    await app.run(`__pill.fleet.fixture({ state: "available" })`);
    await updates(app);
    await app.run(`__pill.showUpdating("0.3.0")`);
    await app.until(`!!document.querySelector('.uph .uphc')`);
    // Hit-tested as if it took the pointer (and with any inert lifted a moment): what is drawn on top answers.
    const top = await app.run(`(() => {
      const c = document.querySelector('.uphc');
      const inert = [];
      for (let e = c; e; e = e.parentElement) if (e.hasAttribute('inert')) (inert.push(e), e.removeAttribute('inert'));
      c.style.pointerEvents = 'auto';
      const r = c.getBoundingClientRect();
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      c.style.pointerEvents = '';
      for (const e of inert) e.setAttribute('inert', '');
      return !!hit?.closest('.uphc');
    })()`);
    assert.equal(top, true, "Settings covers the Updating overlay");
    await app.run(`__pill.showUpdating(null)`);
  } finally {
    await app.close();
  }
});

test("a release of the hub alone: said so, updated with no question, threads untouched, no node count or list", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "hub", known: ${J(known)} })`);
    await updates(app);
    await app.until(`!!${AVAIL}`);

    step("the release says it is the hub's alone, and nothing of interrupting");
    assert.equal(await app.run(value(AVAIL, "Released")), "3 h ago");
    assert.equal(await app.run(value(AVAIL, "Applies to")), "Hub only");
    assert.equal(await app.run(`${AVAIL}.querySelector('[data-scope]').dataset.scope`), "hub");
    assert.equal(await app.run(`!!${AVAIL}.querySelector('[data-interrupts]')`), false);
    await noDot(app, UPD);

    step("Update starts at once: no confirmation, the hub included");
    await app.run(click(AVAIL, "Update"));
    await app.until(`${rollState} === 'rolling'`);
    assert.equal(await app.run(`!!${CONFIRM}`), false, "a confirmation for an update that interrupts nothing");
    assert.deepEqual(await sent(app), [{ name: "fleet.update_start", args: { version: "0.3.0", include_hub: true } }]);

    step("rolling: the hub's update said as such, a bar with no count, no node list, never 0 of 0");
    await app.until(`${value(ROLL, "Applies to")} === 'Hub only'`);
    const bar = `${ROLL}?.querySelector('.upg [role=progressbar]')`;
    assert.equal(await app.run(`${bar}?.getAttribute('aria-label')`), "Updating the hub");
    assert.equal(await app.run(`${bar}.hasAttribute('aria-valuenow')`), false, "a count on the hub's own update");
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /0 of 0|Machines updated/);
    await sleep(400);
    assert.equal(await app.run(`!!${NODES}`), false, "a node list on the hub's own update");
    step("each node's version stays in Places' nodes table while the hub updates");
    if (known.length) {
      await placesTable(app);
      await app.until(PVER).catch(() => assert.fail("the nodes table lost its versions in a hub-only rollout"));
      await updates(app);
    }

    step("done: the hub on the new version, the update named once, nothing else said");
    await app.run(`__pill.fleet.finish()`);
    await app.until(`${RUN}?.textContent === "RunningUp to date0.3.0"`);
    assert.equal(await app.run(rollName), "Updated to 0.3.0");
    assert.equal(await updatedTo(app), 1, "Updated to said more than once");
    assert.equal(await app.run(`!!${NODES}`), false);
    assert.equal(await app.run(`!!(${row(ROLL, "Hub")})`), false, "the hub said to stay behind after a clean update");
    step("and after it: the nodes' versions are still there");
    if (known.length) {
      await placesTable(app);
      await sleep(400);
      assert.equal(await app.run(PVER), true, "the nodes table lost its versions after a hub-only rollout");
    }
    await close(app);

    step("a node rollout just started, before its first word of progress: never said as the hub's update");
    await app.run(`__pill.fleet.fixture({ state: "rolling", fresh: true })`);
    await updates(app);
    await app.until(`!!${ROLL}?.querySelector('[role=progressbar]')`);
    assert.equal(await app.run(`${ROLL}.querySelector('[role=progressbar]').getAttribute('aria-label')`), "Starting update");
    // "Hub only" is the hub's own update (7.12, Updates: "Applies to" with "Hub only", no node changes).
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /Updating the hub|Hub only|0 of 0/);
  } finally {
    await app.close();
  }
});

test("an ended rollout is named once and says what still needs a look: machines away, the hub left behind, or that it was cancelled", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("done, every node updated: named once, no node list");
    await app.run(`__pill.fleet.fixture({ state: "done", nodes: 12, away: false })`);
    await updates(app);
    await app.until(`${RUN}?.textContent === "RunningUp to date0.3.0"`);
    await sleep(400);
    // "Updated to {v}" is said once, as a section's name (the owner's delta 5): main said nothing after a clean update.
    assert.equal(await app.run(rollName), "Updated to 0.3.0");
    assert.equal(await updatedTo(app), 1, "Updated to said more than once");
    assert.equal(await app.run(`!!${NODES}`), false, "a node list after a clean rollout");
    await close(app);

    step("done with nodes away: how many are queued offline, and the list");
    await app.run(`__pill.fleet.fixture({ state: "done", nodes: 12 })`);
    await updates(app);
    await app.until(`${line(ROLL, "Machines updated")} === '1 queued offline'`);
    assert.equal(await app.run(value(ROLL, "Machines updated")), "10 of 11 machines");
    await app.until(`(${NODE_ROWS})?.length === 12`);
    assert.equal(await updatedTo(app), 1, "Updated to said more than once");
    await noDot(app, UPD);
    await close(app);

    step("done, but the hub's own update was skipped: it stays on its version, with why, each its own part");
    await app.run(`__pill.fleet.fixture({ state: "done", scope: "hub", hubSkipped: "desktop_managed" })`);
    await updates(app);
    await app.until(`${value(ROLL, "Hub")} === 'Stays on 0.2.4'`);
    assert.equal(await app.run(line(ROLL, "Hub")), "Updates with the desktop app");
    await noDot(app, UPD);
    await close(app);
    await app.run(`__pill.fleet.fixture({ state: "done", scope: "hub", hubSkipped: "no_watchdog" })`);
    await updates(app);
    await app.until(`${value(ROLL, "Hub")} === 'Stays on 0.2.4' && ${line(ROLL, "Hub")} === 'Updates by hand'`);
    await close(app);

    step("cancelled with nothing left over: said so, no list, the release on offer again");
    await app.run(`__pill.fleet.fixture({ state: "cancelled", nodes: 12, away: false })`);
    await updates(app);
    await app.until(`${rollName} === 'Update to 0.3.0 cancelled'`);
    await sleep(400);
    assert.equal(await app.run(`!!${NODES}`), false, "a node list after a cancel that left nothing");
    assert.equal(await app.run(`!!${AVAIL}`), true, "the release not on offer after a cancel");
    await app.run(`__pill.fleet.clear()`);
  } finally {
    await app.close();
  }
});

test("machines behind the hub's release: offered to the machines alone, shown on one version, the hub left as it is", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const known = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => ({ node: n.id, name: n.name }));
    // `stale`: once the machines caught up, the workspace row still keeps the catch-up; `fleet.status` has none.
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "catchup", nodes: 12, away: false, stale: true, known: ${J(known)} })`);
    await updates(app);
    await app.until(`!!${AVAIL}?.querySelector('[data-scope]')`);

    step("the hub's own release, named for the machines under Running: never \"available\" for what runs");
    assert.equal(await app.run(`${AVAIL}.querySelector('.us-sec-h h2').textContent`), "0.3.1 for machines");
    assert.equal(await app.run(`${RUN}.textContent`), "Running0.3.1");
    assert.equal(await app.run(`${AVAIL}.querySelector('[data-scope]').dataset.scope`), "machines");
    await app.until(`(${NODE_ROWS})?.length === 12`);
    assert.equal(await app.run(`document.querySelector('.us-page').dataset.layout`), "wide", "the Machines table in the narrow column");
    // On the certified build: the hub's release, up to date. Behind it, as the hub says: their own version, never up
    // to date. A sandbox's machine is left out, and says so.
    const listed = await app.run(NODE_ROWS);
    assert.deepEqual([...new Set(listed.map((r) => r.version))].sort(), ["0.2.4", "0.3.1"], "a machine shown on the build, not the release");
    for (const r of listed.filter((r) => r.state !== "Not updated")) assert.equal(r.state, r.version === "0.3.1" ? "Up to date" : "Update available", J(r));
    // It reaches the machines behind, not every one connected.
    const behind = listed.filter((r) => r.state === "Update available").length;
    assert.ok(behind > 0 && behind < listed.length, J(listed));
    assert.equal(await app.run(value(AVAIL, "Applies to")), `${behind} machine${behind === 1 ? "" : "s"}`);
    // The filter counts them as their rows say: never as up to date.
    const options = await app.run(`[...${NODES}.querySelector('.upf select').options].map((o) => o.textContent)`);
    assert.ok(options.includes(`Update available (${behind})`), J(options));
    assert.ok(options.includes(`Up to date (${listed.filter((r) => r.state === "Up to date").length})`), J(options));
    assert.doesNotMatch(await app.run(`${UPD}.textContent`), /\bnodes?\b/i, "the word node on the page");
    await noDot(app, UPD);

    step("Update asks to update the machines, and leaves the hub out");
    await app.run(click(AVAIL, "Update"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Update machines to 0.3.1?");
    assert.equal(await app.run(`${CONFIRM}.querySelector('p.q').textContent`), `${behind} machine${behind === 1 ? " updates" : "s update"}.`);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`!${CONFIRM}`);
    assert.deepEqual(await sent(app), [{ name: "fleet.update_start", args: { version: "0.3.1", include_hub: false } }]);

    step("under way and done: named for the machines, the offer gone though the row still keeps it");
    await app.until(`${rollName} === 'Updating machines to 0.3.1'`);
    await app.run(`__pill.fleet.finish()`);
    await app.until(`${rollName} === 'Machines updated to 0.3.1'`);
    await app.until(`!${AVAIL}`).catch(() => assert.fail("still offered once the machines run it"));
    // Narrow again: the row's stale offer never lays out the table the page no longer shows.
    await app.until(`document.querySelector('.us-page').dataset.layout !== 'wide'`).catch(() => assert.fail("laid out wide for an offer dropped"));
    assert.equal(await app.run(`!!(${row(ROLL, "Hub")})`), false, "the hub said to stay behind");
    assert.equal(await app.run(`${RUN}.textContent`), "RunningUp to date0.3.1");
    await noDot(app, UPD);
    await close(app);

    step("only fleet.status offers it (the row has none yet): offered all the same, the table wide");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "catchup", nodes: 12, away: false, liveOnly: true, known: ${J(known)} })`);
    await updates(app);
    await app.until(`${AVAIL}?.querySelector('.us-sec-h h2')?.textContent === '0.3.1 for machines'`);
    await app.until(`(${NODE_ROWS})?.length === 12`);
    await app.until(`document.querySelector('.us-page').dataset.layout === 'wide'`).catch(() => assert.fail("the Machines table in the narrow column"));
    await close(app);

    step("a catch-up called off is said so, though its release is the one the hub runs");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "catchup", nodes: 12, away: false, known: ${J(known)} })`);
    await updates(app);
    await app.until(`!!${AVAIL}`);
    await app.run(click(AVAIL, "Update"));
    await app.until(`!!${CONFIRM}`);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`${rollState} === 'rolling'`);
    await app.run(click(ROLL, "Cancel"));
    await app.until(`!!${CONFIRM}`);
    await app.run(click(CONFIRM, "Cancel update"));
    await app.until(`${rollState} === 'cancelled'`);
    assert.equal(await app.run(rollName), "Machine update cancelled");
    await close(app);

    step("a catch-up the breaker stopped: its failed and rolled back machines say so, never \"Update available\"");
    // Every machine connected and behind is still reached by the catch-up (`update_available`), the failed and rolled
    // back too: the rollout under way holds them, and its state is what their rows and the filter say.
    await app.run(`__pill.fleet.fixture({ state: "halted", scope: "catchup", nodes: 12, away: false, known: ${J(known)} })`);
    await updates(app);
    await app.until(`${rollState} === 'halted'`);
    assert.equal(await app.run(rollName), "Machine update stopped");
    await app.until(`(${NODE_ROWS})?.length === 12`);
    const halted = await app.run(NODE_ROWS);
    const tally = (rows, said) => rows.filter((r) => r.state === said).length;
    assert.equal(tally(halted, "Failed"), 1, J(halted));
    assert.equal(tally(halted, "Rolled back"), 1, J(halted));
    assert.equal(tally(halted, "Update available"), 0, J(halted));
    const shown = await app.run(`[...${NODES}.querySelector('.upf select').options].map((o) => o.textContent)`);
    assert.ok(shown.includes("Failed (1)"), J(shown));
    assert.ok(shown.includes("Rolled back (1)"), J(shown));
    assert.ok(!shown.some((o) => o.startsWith("Update available")), J(shown));
    await noDot(app, UPD);

    step("the stopped catch-up called off: the catch-up reaches its failed and rolled back machines again");
    await app.run(click(ROLL, "Cancel"));
    await app.until(`!!${CONFIRM}`);
    await app.run(click(CONFIRM, "Cancel update"));
    await app.until(`${rollState} === 'cancelled'`);
    await app.until(`(() => { const l = ${NODE_ROWS}; return !!l && !l.some((r) => r.state === 'Failed' || r.state === 'Rolled back'); })()`);
    const after = await app.run(NODE_ROWS);
    const behindNow = tally(after, "Update available");
    assert.ok(behindNow >= 2, J(after));
    const again = await app.run(`[...${NODES}.querySelector('.upf select').options].map((o) => o.textContent)`);
    assert.ok(again.includes(`Update available (${behindNow})`), J(again));
    assert.ok(!again.some((o) => /^(Failed|Rolled back) \(/.test(o)), J(again));
  } finally {
    await app.close();
  }
});

test("what taking a release does, as the hub says it now: its own machine's threads, a machine back behind, a hub that does not say", async (t) => {
  const app = await openApp({ signal: t.signal });
  const scope = () => app.run(`(() => { const r = ${AVAIL}; return [r.querySelector('[data-scope]').textContent, r.querySelector('[data-scope]').dataset.scope]; })()`);
  const asks = async (lead) => {
    await app.run(click(AVAIL, "Update"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Update to 0.3.0?");
    assert.match(await app.run(`${CONFIRM}.querySelector('p.q').textContent`), lead);
    await app.run(click(CONFIRM, "Cancel"));
    await app.until(`!${CONFIRM}`);
    assert.deepEqual(await sent(app), [], "started without the member's yes");
  };
  try {
    step("the hub's alone, but its swap stops the node on its own machine: its threads are interrupted, so it asks");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "local" })`);
    await updates(app);
    await app.until(`!!${AVAIL}?.querySelector('[data-scope]')`);
    assert.deepEqual(await scope(), ["Hub only", "hub"]);
    await noDot(app, UPD);
    await asks(/^Only the hub updates\.$/);
    await close(app);

    step("the row found it the hub's alone, but a machine came back behind: the hub's word now wins, and it asks");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "hub", liveScope: "nodes" })`);
    await updates(app);
    await app.until(`/^Hub and \\d+ machines$/.test(${AVAIL}?.querySelector('[data-scope]')?.textContent ?? '')`);
    assert.equal((await scope())[1], "nodes");
    await asks(/^The hub and \d+ machines update\.$/);
    await close(app);

    step("the other way round: the hub's alone now, so it starts at once");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "nodes", liveScope: "hub" })`);
    await updates(app);
    await app.until(`${AVAIL}?.querySelector('[data-scope]')?.textContent === 'Hub only'`);
    assert.deepEqual(await scope(), ["Hub only", "hub"]);
    assert.equal(await app.run(`!!${AVAIL}.querySelector('[data-interrupts]')`), false);
    await app.run(click(AVAIL, "Update"));
    await app.until(`${rollState} === 'rolling'`);
    assert.equal(await app.run(`!!${CONFIRM}`), false);
    assert.deepEqual(await sent(app), [{ name: "fleet.update_start", args: { version: "0.3.0", include_hub: true } }]);
    await close(app);

    step("a hub that does not say what it touches: read as interrupting, and it asks");
    await app.run(`__pill.fleet.fixture({ state: "available", scope: "unsaid" })`);
    await updates(app);
    await app.until(`/^Hub and \\d+ machines$/.test(${AVAIL}?.querySelector('[data-scope]')?.textContent ?? '')`);
    await sleep(300);
    assert.equal((await scope())[1], "nodes");
    await asks(/^The hub and \d+ machines update\.$/);
    await app.run(`__pill.fleet.clear()`);
  } finally {
    await app.close();
  }
});

test("one machine updating, at a phone's width: the whole count at the row's end, never '0 o…'", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 1, wave: 0, away: false })`);
    await updates(app);
    await app.until(`${value(ROLL, "Machines updated")} === '0 of 1 machine'`);
    const v = `(${row(ROLL, "Machines updated")})?.querySelector('.us-row-v')`;
    assert.equal(await app.run(`${v}.scrollWidth <= ${v}.clientWidth + 1`), true, "the count is cut off");
    assert.deepEqual(await app.run(`[...${ROLL}.querySelectorAll('.upst > li')].map((li) => li.querySelector('.upst-n').textContent + '|' + (li.querySelector('.upst-d')?.textContent ?? ''))`), ["Machines|Updating", "Hub|Waiting", "Done|"]);
    // The steps stay in the column: nothing scrolls the phone sideways.
    assert.equal(await app.run(`(() => { const c = ${UPD}; const o = ${ROLL}.querySelector('.upst'); return o.getBoundingClientRect().right <= c.getBoundingClientRect().right + 0.5; })()`), true);
    await noDot(app, UPD);
    await close(app);

    step("a machine that failed says why on its row's second line, as the table's Reason does");
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24 })`);
    await updates(app);
    await app.until(`(${line(NODES, "Build box")}) === '0.2.4, Download failed'`);
    await noDot(app, UPD);
  } finally {
    await app.close();
  }
});

test("a tablet's machine table keeps each machine's name whole beside long states and reasons", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24, progress: true })`);
    await updates(app);
    await app.until(`(${NODE_ROWS})?.length === 24`);
    const cut = await app.run(`[...${NODES}.querySelectorAll('table :is(thead th:first-child, tbody th)')].filter((c) => c.scrollWidth > c.clientWidth + 1).map((c) => c.textContent)`);
    assert.deepEqual(cut, [], "machine names cut off");
    assert.equal(await app.run(`document.scrollingElement.scrollWidth <= innerWidth`), true, "the page scrolls sideways");
  } finally {
    await app.close();
  }
});

test("an update under way says how far it has come: stage by stage, a weighted bar", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("a fleet that says its stages: each machine's in words, the bar determinate");
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24, progress: true })`);
    await updates(app);
    await app.until(`(${NODE_ROWS})?.length === 24`);
    const states = (await app.run(NODE_ROWS)).map((n) => n.state);
    assert.ok(states.some((s) => /^Downloading \d+%$/.test(s)), J(states));
    assert.ok(states.includes("Waiting for 2 to finish"), J(states));
    assert.ok(states.includes("Restarting"), J(states));
    const pct = await app.run(`${ROLL}.querySelector('.upg [role=progressbar]').getAttribute('aria-valuenow')`);
    assert.match(pct, /^\d+$/);
    assert.equal(await app.run(`${ROLL}.querySelector('.upg [data-pct]').textContent`), `${pct}%`);
    // The machine filter still buckets them as the hub's states, finer words or not.
    const sel = `${NODES}.querySelector('.upf select')`;
    assert.match(await app.run(`[...${sel}.options].map((o) => o.textContent).join('|')`), /Updating \(\d+\)/);
    await noDot(app, UPD);
    await close(app);

    step("the hub's own wave: its stage on its step");
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 6, wave: 4, progress: true, away: false })`);
    await updates(app);
    await app.until(`/^Downloading \\d+%$/.test(${ROLL}?.querySelector('.upst > li[data-step=hub] .upst-d')?.textContent ?? '')`);
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=hub]').dataset.state`), "active");
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=machines]').dataset.state`), "done");

    step("paused: the step stops with the pause mark, the bar says so and stands still, the clock stops");
    await app.run(`(() => { const b = ${UPD}.querySelector('[data-steer]'); b.click(); })()`);
    await app.until(`${rollState} === 'paused'`);
    await app.until(`${ROLL}.querySelector('.upst > li[data-step=hub]')?.dataset.state === 'stopped'`);
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=hub] .upst-m use')?.getAttribute('href')?.endsWith('i-pause')`), true, "no pause mark");
    assert.equal(await app.run(`${ROLL}.querySelector('.upg [role=progressbar]').getAttribute('aria-label')`), "Update paused");
    const frozen = await app.run(value(ROLL, "Elapsed"));
    assert.match(frozen, /^\d+:\d\d$/);
    await sleep(2_200);
    assert.equal(await app.run(value(ROLL, "Elapsed")), frozen, "Elapsed counts while paused");
    assert.equal(await app.run(`(${line(ROLL, "Elapsed")}) ?? ''`), "", "Last heard while paused");
    await close(app);

    step("halted by the breaker: the step under way warns, the bar says stopped, never progress made of failures");
    await app.run(`__pill.fleet.fixture({ state: "halted", nodes: 24 })`);
    await updates(app);
    await app.until(`${ROLL}?.querySelector('.upst > li[data-step=machines]')?.dataset.state === 'fault'`);
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=machines] .upst-m use')?.getAttribute('href')?.endsWith('i-warn')`), true, "no warning mark");
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=machines] .upst-d').textContent`), "Stopped");
    assert.equal(await app.run(`${ROLL}.querySelector('.upg [role=progressbar]').getAttribute('aria-label')`), "Update stopped");
    assert.equal(await app.run(`${ROLL}.querySelector('.upst > li[data-step=machines]').getAttribute('aria-current')`), "step");
    // Heard once: its words, never "Stopped, paused".
    assert.doesNotMatch(await app.run(`${ROLL}.querySelector('.upst').textContent`), /paused/);
    await close(app);

    step("a hub quiet a while: when it last heard, under Elapsed, never a row of its own");
    await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 24, heardAgo: 45000 })`);
    await updates(app);
    await app.until(`/^Last heard \\d+ s ago$/.test(${line(ROLL, "Elapsed")} ?? '')`);
    assert.equal(await app.run(`!!(${row(ROLL, "Last heard")})`), false);
    await noDot(app, UPD);
  } finally {
    await app.close();
  }
});

test("Auto-update: always in Version, off until picked, each pick kept by the hub, and set elsewhere the row follows", async (t) => {
  const app = await openApp({ signal: t.signal });
  const AUTO = `${UPD}?.querySelector('[data-row=auto-update]')`;
  const auto = `(() => { const r = ${AUTO}; const s = r?.querySelector('select'); return r && { checked: s?.selectedOptions[0]?.textContent, said: r.querySelector('.us-row-s')?.textContent, shown: r.querySelector('.us-pick-v')?.textContent, labelled: !!s && s.getAttribute('aria-labelledby') === r.querySelector('.us-row-n')?.id }; })()`;
  const choose = (name) => app.run(`(() => { const s = ${AUTO}.querySelector('select'); s.focus(); s.value = [...s.options].find((o) => o.textContent === ${J(name)}).value; s.dispatchEvent(new Event('change', { bubbles: true })); return document.activeElement === s; })()`);
  const saved = () => rows(app.hub, "workspace")[0]?.auto_update ?? "off";
  const kept = async (want) => {
    for (let i = 0; i < 100 && saved() !== want; i++) await sleep(100);
    assert.equal(saved(), want);
  };
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    await updates(app);
    await app.until(`!!${AUTO}`, 15_000);

    step("off by default, said as its choice and its line, on a hub that does not offer Redpill too");
    assert.equal(saved(), "off");
    assert.deepEqual(await app.run(auto), { checked: "Off", said: "Check automatically; start updates manually", shown: "Off", labelled: true });
    const order = await app.run(`[...${SEC("Version")}.querySelectorAll('.us-rows > li .us-row-n')].map((n) => n.textContent)`);
    assert.deepEqual(order, ["Running", "What's new", "Auto-update", "Notifications"], J(order));

    step("Non-interrupting only, then All updates: shown at once, kept by the hub, focus left on the choice");
    assert.equal(await choose("Non-interrupting only"), true);
    await app.until(`(${auto})?.checked === 'Non-interrupting only'`, 10_000);
    await kept("non_interrupting");
    assert.equal((await app.run(auto)).said, "Install updates that don't interrupt running threads");
    assert.equal(await choose("All updates"), true);
    await kept("all");
    await app.until(`(${auto})?.said === 'Install every release on this track automatically'`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item [data-tone=fault], .us-page .why:not(:empty)')`), false, "a refusal said");

    step("set elsewhere (the command line): the row follows");
    execFileSync(HUB, ["cmd", "workspace.set_auto_update", J({ auto_update: "off" }), "--data", app.hub]);
    await app.until(`(${auto})?.checked === 'Off'`, 15_000);
    assert.equal(saved(), "off");

    step("a pick the hub refuses: a fault toast in the hub's words, the choice back on what is saved, the focus kept");
    // The hub refusing it, as it would a member who is not the owner: the page's engine answers it itself.
    await app.run(`(() => {
      const e = __pill.the();
      e.__realSend ??= e.send;
      e.send = (n, a, o) => (n === "workspace.set_auto_update" ? { answer: Promise.resolve({ id: "stub", ok: false, reason: "only the owner changes automatic updates", rejected: { why: "not_allowed" } }) } : e.__realSend.call(e, n, a, o));
      return true;
    })()`);
    const toastsBefore = await app.run(`document.querySelectorAll('.u-toast-card').length`);
    assert.equal(await choose("All updates"), true);
    const said = await app.until(`(() => { const c = [...document.querySelectorAll('.u-toast-card')].at(-1); return c && /only the owner changes automatic updates/i.test(c.textContent) ? { tone: c.dataset.tone ?? '', text: c.textContent.trim() } : false; })()`, 10_000);
    assert.equal(said.tone, "fault", J(said));
    assert.ok(await app.run(`document.querySelectorAll('.u-toast-card').length`) > toastsBefore, "no toast said it");
    await app.until(`(${auto})?.checked === 'Off' && (${auto})?.shown === 'Off' && (${auto})?.said === 'Check automatically; start updates manually'`, 10_000);
    assert.equal(await app.run(`document.activeElement === ${AUTO}.querySelector('select')`), true, "the focus left the choice");
    assert.equal(saved(), "off", "the refused pick was kept");
    await app.run(`(() => { const e = __pill.the(); if (e.__realSend) (e.send = e.__realSend), delete e.__realSend; return true; })()`);

    step("during an update the choice stays open: it is the next release's, not this one's");
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await app.until(`!!${AUTO} && !${AUTO}.querySelector('select').disabled`, 10_000);
    await app.run(`__pill.fleet.clear()`);
  } finally {
    await app.close();
  }
});

/**
 * The desktop shell's updater stood in before the page loads (`__PILL_TEST_UPDATER__`, desktopUpdater.ts): it says
 * `__updater.state`, moved by the test (`__updater.move`) or by what the page asks of it, each ask kept in
 * `__updater.sent`. A download begins and goes no further by itself.
 */
const UPDATER = (state = {}) => `(() => {
  if (window.top !== window) return;
  const heard = new Set();
  const u = (window.__updater = {
    sent: [],
    found: '0.3.0',
    state: { current_version: '0.2.4', channel: 'stable', channel_pinned: false, install_mode: 'self_update', phase: 'idle', version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1797000000, error_code: null, ...${J(state)} },
    move(to) { Object.assign(u.state, to); for (const cb of heard) cb({ ...u.state }); return { ...u.state }; },
  });
  const offered = () => ({ phase: 'available', version: u.found, published_at: Math.floor(Date.now() / 1000) - 10800, bytes_done: null, bytes_total: 490000000, error_code: null });
  const asked = (name, to, args) => { u.sent.push(args ? [name, args] : [name]); return u.refuse ? Promise.reject(u.refuse === true ? 'not allowed' : u.refuse) : Promise.resolve(u.move(to())); };
  const quiet = () => ['downloading', 'verifying', 'ready', 'restarting'].includes(u.state.phase);
  window.__PILL_TEST_UPDATER__ = {
    version: 1,
    getState: () => Promise.resolve({ ...u.state }),
    checkNow: (r) => asked('check', () => (quiet() ? {} : u.offline ? { phase: 'error', version: null, error_code: 'offline' } : u.found ? { ...offered(), channel: r?.channel ?? u.state.channel } : { phase: 'idle', version: null, error_code: null }), { ...r }),
    download: (r) => asked('download', () => ({ phase: 'downloading', bytes_done: 0, error_code: null }), r?.autoRestart ? { autoRestart: true } : undefined),
    cancelRestart: () => asked('cancelRestart', () => ({ restart_at: null })),
    cancel: () => asked('cancel', () => ({ phase: 'available', bytes_done: null })),
    restartToUpdate: () => asked('restart', () => ({ phase: 'restarting', bytes_done: null })),
    setChannel: (channel) => asked('channel', () => ({ channel })),
    onState: (cb) => (heard.add(cb), () => heard.delete(cb)),
  };
})();`;
/** The page loaded again with that shell, or (null) with none. */
async function withShell(app, state) {
  if (app.__shell) await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: app.__shell });
  app.__shell = state === null ? null : (await app.send("Page.addScriptToEvaluateOnNewDocument", { source: UPDATER(state) })).identifier;
  app.__loads = (app.__loads ?? 0) + 1;
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?load=${app.__loads}` });
  await app.until(`location.search === '?load=${app.__loads}' && !!window.__pill?.fleet && !!__pill.the?.()?.status?.caughtUp`, 30_000);
}
const move = (app, to) => app.run(`(__updater.move(${J(to)}), true)`);
const asked = (app) => app.run(`JSON.parse(JSON.stringify(__updater.sent.filter(([n]) => n !== 'check')))`);
/** The desktop app's own section, its phase and its buttons. */
const OWN = `${UPD}?.querySelector('section[data-desktop]')`;
const ownPhase = `${OWN}?.dataset.desktop`;
const ownName = `${OWN}?.querySelector('.us-sec-h h2')?.textContent`;
/** Those that show: a section draws its action twice, at its head and as the phone's last row, one of them hidden. */
const buttons = (within) => `[...(${within}?.querySelectorAll('button') ?? [])].filter((b) => b.checkVisibility()).map((b) => b.textContent.trim())`;
const names = (within) => `[...(${within}?.querySelectorAll('.us-row-n') ?? [])].filter((n) => n.checkVisibility()).map((n) => n.textContent.trim())`;
const TOAST = `document.querySelector('.u-toast-card[data-update], [data-update].u-toast-card, .u-toast-item [data-update]') ?? [...document.querySelectorAll('.u-toast-card')].find((c) => /0\\.3\\.0/.test(c.textContent))`;

/** The page's shell says this window shows another device's hub, or (false) its own again (`shell/workspace.ts`). */
const connected = (app, on = true) =>
  app.run(`(() => {
    const no = () => Promise.resolve({ ok: false, why: 'busy' });
    window.__PILL_DESKTOP__ = ${on} ? { workspace: { version: 1, mode: 'connected', computer: 'Laptop', local: 'used', name: 'Studio', entry: null, fault: null, connect: no, disconnect: no, useThisComputer: no, retry: no, rename: no } } : undefined;
    return true;
  })()`);
/** The toasts up now (not one leaving), each as its words and its buttons. */
const toasts = (app) => app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].map((c) => c.textContent.trim())`);
const toastUp = (app, words, ms = 10_000) => app.until(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].some((c) => c.textContent.includes(${J(words)}))`, ms).catch(async () => assert.fail(`no toast "${words}": ${J(await toasts(app))}`));
const noToast = async (app, words) => assert.equal((await toasts(app)).some((t) => t.includes(words)), false, `a toast "${words}"`);
const pressToast = (app, words, label) => app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => c.textContent.includes(${J(words)})).querySelectorAll('button').forEach((b) => b.textContent.trim() === ${J(label)} && b.click())`);

test("The desktop app updates itself from Updates: found, downloaded with its bytes, stopped, taken again, checked, and put in as it restarts; the hub is never asked", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await withShell(app, {});
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await updates(app);

    step("found: one section, named for the version, with the page's one main action");
    await app.until(`${ownPhase} === 'available' && ${ownName} === '0.3.0 available'`, 15_000);
    assert.equal(await app.run(`!!${AVAIL}`), false, "the hub's own offer beside it");
    await app.until(`${value(OWN, "Size")} === '490 MB'`);
    assert.deepEqual(await app.run(names(OWN)), ["Released", "Size"]);
    assert.deepEqual(await app.run(buttons(OWN)), ["Update"]);
    await noDot(app, UPD);

    step("Update: the bar, its bytes and Cancel, with focus on it");
    await app.run(`(() => { const b = ${button(OWN, "Update")}; b.focus(); b.click(); })()`);
    await app.until(`${ownPhase} === 'downloading'`);
    await app.until(`document.activeElement === ${button(OWN, "Cancel")}`, 5_000).catch(async () => assert.fail(`focus is on ${await focusAt(app)}, not Cancel`));
    await move(app, { bytes_done: 206_000_000 });
    await app.until(`${OWN}.querySelector('[data-pct]')?.textContent === '42%'`);
    assert.equal(await app.run(ownName), "Update to 0.3.0");
    assert.deepEqual(await app.run(`(() => { const b = ${OWN}.querySelector('[role=progressbar]'); return [b.getAttribute('aria-label'), b.getAttribute('aria-valuenow')]; })()`), ["Downloading 0.3.0", "42"]);
    assert.equal(await app.run(`${OWN}.querySelector('[data-bytes]').textContent`), "206 MB / 490 MB");
    assert.deepEqual(await app.run(names(OWN)), [], "a row that says the bar again");
    assert.deepEqual(await app.run(buttons(OWN)), ["Cancel"]);
    assert.equal(await app.run(`${UPD}.querySelector('[data-check]').getAttribute('aria-disabled')`), "true", "a look offered in the download's way");

    step("Cancel: offered again, focus on Update");
    await sleep(700);
    await app.run(click(OWN, "Cancel"));
    await app.until(`${ownPhase} === 'available' && document.activeElement === ${button(OWN, "Update")}`, 5_000).catch(async () => assert.fail(`focus is on ${await focusAt(app)}, not Update`));

    step("taken again: checked, then ready, said so");
    await app.run(click(OWN, "Update"));
    await app.until(`${ownPhase} === 'downloading' && !!${button(OWN, "Cancel")}`);
    // The second click of a double click lands on Cancel: it stops nothing.
    await app.run(click(OWN, "Cancel"));
    await sleep(300);
    assert.equal((await asked(app)).filter(([n]) => n === "cancel").length, 1, "a double click on Update stopped it");
    assert.equal(await app.run(ownPhase), "downloading");
    await move(app, { phase: "verifying", bytes_done: 490_000_000 });
    await app.until(`${OWN}.querySelector('.upg-n')?.textContent === 'Verifying'`);
    assert.deepEqual(await app.run(`[${OWN}.querySelector('[role=progressbar]').getAttribute('aria-valuenow'), !!${OWN}.querySelector('[data-pct], [data-bytes]')]`), ["100", false]);
    await move(app, { phase: "ready", bytes_done: null });
    await app.until(`${ownPhase} === 'ready'`);
    assert.equal(await app.run(ownName), "0.3.0 ready");
    assert.deepEqual(await app.run(names(OWN)), ["Status", "On quit", "Interrupts"]);
    assert.equal(await app.run(value(OWN, "Status")), "Pending restart");
    assert.equal(await app.run(value(OWN, "On quit")), "Installs automatically");
    assert.match(await app.run(value(OWN, "Interrupts")), /^\d+ running threads?$/);
    assert.deepEqual(await app.run(buttons(OWN)), ["Restart to update"]);
    // Over the page that says it, no toast.
    await app.until(`!(${TOAST})`, 5_000);
    await sleep(500);
    assert.equal(await app.run(`!!(${TOAST})`), false, "its toast over the page that says it");

    step("Restart to update with threads running: asked first, with what stops");
    await app.until(`__pill.the().status.caughtUp`);
    const running = rows(app.hub, "thread").filter((r) => r.state === "running").length;
    assert.ok(running > 0, "the demo runs no thread");
    await app.run(click(OWN, "Restart to update"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Restart to update?'`);
    assert.match(await app.run(`${CONFIRM}.textContent`), /Pill reopens on 0\.3\.0\..*Running threads/);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["download", "cancel", "download"], "restarted before it was agreed to");
    assert.deepEqual((await asked(app)).filter(([n]) => n === "download").map(([, a]) => a), [{ autoRestart: true }, { autoRestart: true }], "asked for by a person: it restarts by itself");

    step("refused while the last update has not proved itself: said, and as ready as before");
    await app.run(`(__updater.refuse = 'settling', true)`);
    await app.run(click(CONFIRM, "Restart"));
    await toastUp(app, "Last update still finishing");
    await app.until(`!${CONFIRM}`);
    assert.equal(await app.run(ownPhase), "ready");
    await app.run(`(__updater.refuse = false, true)`);
    await app.run(click(OWN, "Restart to update"));
    await app.until(`!!${CONFIRM}`);
    await app.run(click(CONFIRM, "Restart"));
    await app.until(`${ownPhase} === 'restarting' && !${CONFIRM}`);
    assert.equal(await app.run(`${OWN}.querySelector('.upg-n').textContent`), "Installing");
    assert.equal(await app.run(`!!${OWN}.querySelector('.pfm.ind') && !${OWN}.querySelector('[data-pct]')`), true, "a share made up for a restart");
    assert.deepEqual(await app.run(buttons(OWN)), []);
    assert.deepEqual(await sent(app), [], "a rollout was asked of the hub");
    await noDot(app, UPD);
  } finally {
    await app.close();
  }
});

test("The desktop app's update that did not go says why and is tried again; one it cannot put in says how; the toast offers a staged one", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("failed: why in fixed words, Retry, and where a build is had by hand");
    await withShell(app, { phase: "error", version: "0.3.0", published_at: Math.floor(Date.now() / 1000) - 10_800, error_code: "fetch_failed", bytes_total: 490_000_000 });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await updates(app);
    await app.until(`${ownPhase} === 'error'`, 15_000);
    assert.equal(await app.run(value(OWN, "Reason")), "Download failed");
    assert.equal(await app.run(`${OWN}.querySelector('a').href`), "https://pill.dev/download");
    assert.deepEqual(await app.run(buttons(OWN)), ["Retry"]);
    await app.run(click(OWN, "Retry"));
    await app.until(`${ownPhase} === 'downloading'`);

    step("refused by the shell: said, and nothing moved");
    await move(app, { phase: "available", bytes_done: null });
    await app.run(`(__updater.refuse = true)`);
    await app.until(`!!${button(OWN, "Update")}`);
    await app.run(click(OWN, "Update"));
    await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => /Update not started/.test(c.textContent))`);
    assert.equal(await app.run(ownPhase), "available");
    await app.run(`(__updater.refuse = false, true)`);

    step("where the app cannot be written: how to have it updated, and no button that cannot");
    await move(app, { install_mode: "read_only" });
    await app.until(`!!(${row(OWN, "Install")})`);
    assert.match(await app.run(value(OWN, "Install")), /^(Drag to Applications|Move Pill to your home folder)$/);
    assert.deepEqual(await app.run(names(OWN)), ["Released", "Download", "Install"], "the build is had first");
    assert.deepEqual(await app.run(buttons(OWN)), []);
    // After an attempt that failed the same rows, calm: Retry could not help.
    await move(app, { phase: "error", error_code: "read_only" });
    await app.until(`${ownPhase} === 'error'`);
    assert.equal(await app.run(ownName), "0.3.0 available");
    assert.deepEqual([await app.run(names(OWN)), await app.run(buttons(OWN))], [["Released", "Download", "Install"], []]);
    await move(app, { phase: "available", error_code: null });
    await move(app, { install_mode: "package_manager" });
    await app.until(`${ownPhase} === 'available' && ['Package manager', 'Drag to Applications'].includes(${value(OWN, "Install")})`);
    // On Windows the download is the installer: nothing more to say.
    await app.run(`(Object.defineProperty(navigator, 'platform', { configurable: true, get: () => 'Win32' }), Object.defineProperty(navigator, 'userAgent', { configurable: true, get: () => 'Windows NT 10.0' }), true)`);
    await move(app, { install_mode: "read_only" });
    await move(app, { install_mode: "package_manager" });
    await app.until(`!(${row(OWN, "Install")})`);
    assert.deepEqual(await app.run(names(OWN)), ["Released", "Download"]);
    await app.run(`(delete navigator.platform, delete navigator.userAgent, true)`);
    assert.equal(await app.run(`${OWN}.querySelector('a').href`), "https://pill.dev/download");

    step("a release with no desktop build: calm, and nothing to press");
    await move(app, { install_mode: "self_update", phase: "idle", version: "0.3.0", error_code: "no_desktop_build" });
    await app.until(`${value(OWN, "Status")} === 'No desktop build yet'`);
    assert.deepEqual(await app.run(buttons(OWN)), []);

    step("offered by the hub alone, and the app cannot look: the press says why, and nothing is downloaded");
    await app.run(`(__updater.offline = true, __updater.sent.length = 0, true)`);
    await move(app, { phase: "error", version: null, error_code: "offline" });
    await app.until(`${ownPhase} === 'available' && !!${button(OWN, "Update")}`);
    await app.run(click(OWN, "Update"));
    await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => /No connection/.test(c.textContent))`, 5_000);
    assert.deepEqual(await asked(app), [], "a download of nothing");
    assert.equal(await app.run(ownPhase), "available", "still offered");
    await app.run(`(__updater.offline = false, true)`);

    step("Check for updates asks the app and the hub");
    await app.run(`(__updater.sent.length = 0, true)`);
    await app.run(`${UPD}.querySelector('[data-check]').click()`);
    await app.until(`__updater.sent.length === 1 && __pill.fleet.sent().some((s) => s.name === 'fleet.check')`);
    assert.deepEqual(await app.run(`JSON.parse(JSON.stringify(__updater.sent))`), [["check", { channel: "stable" }]]);
    await app.until(`${ownPhase} === 'available'`);

    step("staged, over Home: a toast with Restart, which asks on Updates while threads run");
    await close(app);
    await move(app, { phase: "ready", bytes_done: null });
    const toast = await app.until(`(() => { const c = [...document.querySelectorAll('.u-toast-card')].find((x) => /0\\.3\\.0 ready/.test(x.textContent)); return c ? [...c.querySelectorAll('button')].map((b) => b.textContent.trim()) : false; })()`, 10_000);
    assert.ok(toast.includes("Restart"), J(toast));
    await app.run(`[...document.querySelectorAll('.u-toast-card button')].find((b) => b.textContent.trim() === 'Restart').click()`);
    await app.until(`location.hash === '#/settings/updates' && ${CONFIRM}?.querySelector('h2')?.textContent === 'Restart to update?'`, 15_000);
    assert.equal((await asked(app)).some(([n]) => n === "restart"), false);
    await app.run(click(CONFIRM, "Restart"));
    await app.until(`${ownPhase} === 'restarting'`);
    assert.equal((await asked(app)).filter(([n]) => n === "restart").length, 1);
  } finally {
    await app.close();
  }
});

test("A hub the desktop app updates: its machines update without it, a browser on it says where it updates, and on another hub the app updates itself alone", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("machines behind: the app's own update, and theirs beside it, the hub left out");
    await withShell(app, {});
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 4, away: false })`);
    await updates(app);
    await app.until(`${ownPhase} === 'available' && ${AVAIL}?.dataset.secName === '0.3.0 for machines'`, 15_000);
    assert.equal(await app.run(value(OWN, "Applies to")), "Desktop app", "beside the machines' own");
    assert.equal(await app.run(value(AVAIL, "Applies to")), "4 machines");
    assert.deepEqual(await app.run(buttons(AVAIL)), ["Update machines"]);
    await app.run(click(AVAIL, "Update machines"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Update machines to 0.3.0?'`);
    assert.match(await app.run(`${CONFIRM}.textContent`), /4 machines update\./);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`${rollState} === 'rolling'`);
    assert.deepEqual(await sent(app), [{ name: "fleet.update_start", args: { version: "0.3.0", include_hub: false } }]);
    assert.equal(await app.run(rollName), "Updating machines to 0.3.0");
    assert.equal(await app.run(`!!(${row(ROLL, "Hub")})`), false, "the hub said to stay behind beside its own update");
    assert.equal(await app.run(ownPhase), "available", "its own is still there to take");

    step("an ended rollout of the hub alone, which the desktop app updates, is not said to have updated anything");
    await app.run(`__pill.fleet.fixture({ state: "done", scope: "hub", desktopManaged: true, nodes: 0 })`);
    await app.until(`!${ROLL}`);
    assert.equal(await updatedTo(app), 0);

    step("a browser on that hub: where it updates from, no button that cannot");
    await withShell(app, null);
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await updates(app);
    await app.until(`${UPD}?.querySelector('section[data-from-desktop]')?.dataset.secName === '0.3.0 available'`, 15_000);
    const FROM = `${UPD}.querySelector('section[data-from-desktop]')`;
    assert.deepEqual(await app.run(names(FROM)), ["Released", "Update in"]);
    assert.equal(await app.run(value(FROM, "Update in")), "Desktop app");
    assert.deepEqual(await app.run(buttons(FROM)), []);
    assert.equal(await app.run(`!!${OWN}`), false);

    step("the desktop app on another hub: that hub's update as ever, and its own named for the app");
    await withShell(app, { phase: "available", version: "0.3.0", bytes_total: 490_000_000 });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: false })`);
    await updates(app);
    await app.until(`${AVAIL}?.dataset.secName === '0.3.0 available' && ${ownName} === 'Desktop app'`, 15_000);
    assert.deepEqual(await app.run(buttons(AVAIL)), ["Update"]);
    assert.deepEqual(await app.run(names(OWN)), ["Running", "Available", "Size"]);
    assert.deepEqual([await app.run(value(OWN, "Running")), await app.run(value(OWN, "Available"))], ["0.2.4", "0.3.0"]);
    assert.equal(await app.run(`${button(OWN, "Update")}.getAttribute('aria-label')`), "Update desktop app", "two buttons of one name");
    await app.run(click(OWN, "Update"));
    await app.until(`${OWN}?.querySelector('.upg-n')?.textContent === 'Downloading 0.3.0'`);
    assert.deepEqual(await sent(app), []);
  } finally {
    await app.close();
  }
});

/** Settings' list beside a page: the row Updates ends in its count, in no fault's colour, and says `words` to a screen reader. */
const listed = (app, words) => app.until(`(() => { const r = [...document.querySelectorAll('.us-side-row')].find((x) => x.querySelector('.us-side-t')?.textContent === 'Updates'); return r?.getAttribute('aria-label') === ${J(`Updates, ${words}`)} && r.querySelector('.us-side-n')?.textContent === '1' && 'calm' in r.dataset; })()`, 10_000);

test("The desktop app's toasts: a staged update stays until it is put off, and Settings then says it; one that failed is said where Updates is not open", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("a swap that failed, as Pill opens again: said, and seen once Updates is open");
    await withShell(app, { phase: "error", version: "0.3.0", error_code: "swap_failed", bytes_total: 490_000_000 });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await toastUp(app, "0.3.0 not installed", 15_000);
    await sleep(800);
    await noToast(app, "is available");
    await pressToast(app, "0.3.0 not installed", "View");
    await app.until(`location.hash === '#/settings/updates' && ${ownPhase} === 'error'`, 15_000);
    assert.equal(await app.run(value(OWN, "Reason")), "Couldn't install");
    await close(app);
    await sleep(800);
    await noToast(app, "0.3.0");

    step("a download begun, then left: its failure is said over Home");
    await updates(app);
    await app.until(`!!${button(OWN, "Retry")}`);
    await app.run(click(OWN, "Retry"));
    await app.until(`${ownPhase} === 'downloading'`);
    await close(app);
    await move(app, { phase: "error", bytes_done: null, error_code: "fetch_failed" });
    await toastUp(app, "0.3.0 not downloaded");
    await sleep(500);
    await noToast(app, "is available");

    step("ready while Updates is open: said there alone, and over Home once it is left");
    await updates(app);
    await move(app, { phase: "ready", error_code: null });
    await app.until(`${ownPhase} === 'ready'`);
    await noToast(app, "0.3.0 ready");
    await close(app);
    await toastUp(app, "0.3.0 ready");
    await toastUp(app, "Pending restart");

    step("it stays past any toast's time, until it is put off; then Settings alone says it, until a newer one is ready");
    await sleep(8_500);
    await toastUp(app, "0.3.0 ready", 100);
    await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => /0\\.3\\.0 ready/.test(c.textContent)).querySelector('.u-toast-x').click()`);
    await app.until(`![...document.querySelectorAll('.u-toast-card')].some((c) => /0\\.3\\.0 ready/.test(c.textContent))`, 5_000);
    await app.run(`(location.hash = '#/settings', true)`);
    await listed(app, "0.3.0 · Pending restart");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(800);
    await noToast(app, "0.3.0 ready");
    await move(app, { version: "0.3.1" });
    await toastUp(app, "0.3.1 ready");
  } finally {
    await app.close();
  }
});

test("Auto-update downloads the desktop app's update by itself: only while it is on, never again once stopped, and a newer one afresh", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const downloads = async () => (await asked(app)).filter(([n]) => n === "download").length;
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    step("off: found, and left for the person");
    await withShell(app, { phase: "available", version: "0.3.0", bytes_total: 490_000_000 });
    await sleep(1_500);
    assert.equal(await downloads(), 0);

    step("on: begun once, whatever the state says meanwhile");
    cmd(app.hub, "workspace.set_auto_update", { auto_update: "all" });
    await app.until(`__updater.state.phase === 'downloading'`, 15_000);
    await move(app, { bytes_done: 5_000_000 });
    assert.equal(await downloads(), 1);
    assert.deepEqual((await asked(app)).find(([n]) => n === "download"), ["download"], "had ahead: whether it restarts is the hub's to say");

    step("stopped: not begun again, nor after the next look finds it still there");
    await updates(app);
    await app.until(`!!${button(OWN, "Cancel")}`);
    await app.run(click(OWN, "Cancel"));
    await app.until(`${ownPhase} === 'available'`);
    await move(app, { checked_at: 1_797_003_600 });
    await sleep(1_200);
    assert.equal(await downloads(), 1, "begun again after Cancel");

    step("a newer release is another matter");
    await move(app, { version: "0.3.1", checked_at: 1_797_007_200 });
    await app.until(`__updater.state.phase === 'downloading'`, 10_000);
    assert.equal(await downloads(), 2);
  } finally {
    await app.close();
  }
});

test("Connected to another device's hub, the desktop app keeps its own track and downloads nothing by itself, and still says it has an update", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await withShell(app, {});
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    await sleep(500);
    await connected(app);
    await app.run(`(__updater.sent.length = 0, true)`);

    step("that hub on Redpill with Auto-update on: nothing is asked of the app");
    cmd(app.hub, "workspace.set_release_channel", { release_channel: "redpill" });
    cmd(app.hub, "workspace.set_auto_update", { auto_update: "all" });
    for (let i = 0; i < 100 && rows(app.hub, "workspace")[0]?.auto_update !== "all"; i++) await sleep(100);
    await move(app, { phase: "available", version: "0.3.0", bytes_total: 490_000_000 });
    await toastUp(app, "0.3.0 is available");
    await sleep(1_500);
    assert.deepEqual(await app.run(`JSON.parse(JSON.stringify(__updater.sent))`), [], "that hub's track or settings reached this app");

    step("View update: seen, and not said again; a look asked for names no channel");
    await pressToast(app, "0.3.0 is available", "View update");
    await app.until(`location.hash === '#/settings/updates' && ${ownName} === 'Desktop app'`, 15_000);
    await app.run(`${UPD}.querySelector('[data-check]').click()`);
    await app.until(`__updater.sent.length === 1`);
    assert.deepEqual(await app.run(`JSON.parse(JSON.stringify(__updater.sent))`), [["check", {}]]);
    await close(app);
    await sleep(800);
    await noToast(app, "0.3.0 is available");

    step("ready: its toast restarts at once, for that hub's threads go on without it");
    await move(app, { phase: "ready" });
    await toastUp(app, "0.3.0 ready");
    await pressToast(app, "0.3.0 ready", "Restart");
    await app.until(`__updater.state.phase === 'restarting'`, 5_000);
    assert.equal(await app.run(`!!${CONFIRM}`), false);
  } finally {
    await app.close();
  }
});

/** The running threads' list as a slow worker leaves it: not read until `__heldThreads()`, or until it is given none (`__heldThreads([])`). Set before Updates opens. */
const HOLD_THREADS = `(() => {
  const p = __pill.the(), list = p.list.bind(p), watchList = p.watchList.bind(p), waiting = [];
  let read = false, given;
  const running = (s) => s?.kind === 'thread' && s.where?.state === 'running';
  p.list = (s) => (!running(s) ? list(s) : !read ? undefined : given ?? list(s));
  p.watchList = (s, cb) => {
    if (!running(s) || (read && !given)) return watchList(s, cb);
    let stop = () => {}, gone = false;
    const go = () => { if (gone) return; if (given) return cb(given); stop = watchList(s, cb); const now = list(s); if (now) cb(now); };
    if (read) queueMicrotask(go);
    else waiting.push(go);
    return () => { gone = true; stop(); };
  };
  window.__heldThreads = (keys) => { read = true; given = keys; waiting.forEach((go) => go()); return waiting.length; };
  return true;
})()`;
/**
 * The confirm that is up: whether it is checking, which of its buttons can be pressed, how tall it is and where its buttons
 * stand, and from the words of its sentence to those of its answer, and from those to its buttons.
 */
const CHECKING = `(() => {
  const c = ${CONFIRM}, says = c.querySelector('.us-none, .us-stops, .us-stops-fail');
  const ink = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
  const words = says.matches('.us-stops-fail') ? [says.firstChild] : [...says.querySelectorAll('.us-row-n, .us-row-s')], first = ink(words[0] ?? says), last = ink(words.at(-1) ?? says);
  return {
    waits: !!c.querySelector('.us-stops-wait'),
    none: /Nothing else stops/.test(c.textContent),
    says: says.textContent.trim(),
    pressable: [...c.querySelectorAll('.pcfb button')].filter((b) => !b.disabled).map((b) => b.textContent.trim()),
    tall: c.offsetHeight,
    buttons: c.offsetTop + c.querySelector('.pcfb').offsetTop,
    gaps: [first.top - ink(c.querySelector(':scope > p.q')).bottom, c.querySelector('.pcfb').getBoundingClientRect().top - last.bottom].map(Math.round),
  };
})()`;
/** Checking, whichever confirm it is: it says so in words, and only Cancel can be pressed. */
const isChecking = (at) => assert.deepEqual([at.waits, at.none, at.says, at.pressable], [true, false, "Checking what stops", ["Cancel"]]);
/** Nothing in it stands apart: no room kept for an answer longer than the one it has. */
const isClose = (what, at) => assert.ok(at.gaps.every((g) => g >= 12 && g <= 20), `${what}: its answer stands apart: ${at.gaps}`);
/** A thread the running threads' list holds and the page never gets: with it, the check does not end. */
const NOT_IN = "thr_01MB0000000000000000000000";
/** Its fade done: before, it is drawn a little smaller than it is. */
const STOOD = `(() => { const c = ${CONFIRM}; return !!c && getComputedStyle(c).opacity === '1' && !c.getAnimations().length; })()`;

test("Restart to update before the running threads are read: the confirm says it is checking, never that nothing stops", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await withShell(app, { phase: "ready", version: "0.3.0" });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await app.run(HOLD_THREADS);
    await updates(app);
    await app.until(`${ownPhase} === 'ready'`, 15_000);
    await app.run(click(OWN, "Restart to update"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Restart to update?'`);
    isChecking(await app.run(CHECKING));
    await app.run(click(CONFIRM, "Restart"));
    assert.ok((await app.run(`__heldThreads()`)) > 0, "nothing was held");
    await app.until(`!${CONFIRM}.querySelector('.us-stops-wait') && /Running threads/.test(${CONFIRM}.textContent)`, 10_000);
    assert.deepEqual((await app.run(CHECKING)).pressable, ["Cancel", "Restart"]);
    assert.deepEqual(await asked(app), [], "restarted before it was agreed to");
  } finally {
    await app.close();
  }
});

test("A confirm says what stops where it was checking, be it nothing or many threads: its buttons stay where they are", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // Threads this page has: it never ends checking for one it is not given.
    const ids = await app.run(`new Promise((done) => __pill.the().watchList({ kind: 'thread' }, (all) => all?.length >= 8 && done(all.slice(0, 8))))`);
    for (const [what, counts, open, ok] of [
      ["Restart to update", [0, 1, 3, 8], async () => {
        await withShell(app, { phase: "ready", version: "0.3.0" });
        await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
        await app.run(HOLD_THREADS);
        await updates(app);
        await app.until(`${ownPhase} === 'ready'`, 15_000);
        return click(OWN, "Restart to update");
      }, "Restart"],
      ["Update", [3, 0], async () => {
        await withShell(app, null);
        await app.run(`__pill.fleet.fixture({ state: "available" })`);
        await app.run(HOLD_THREADS);
        await updates(app);
        await app.until(`!!${AVAIL}`, 15_000);
        return click(AVAIL, "Update");
      }, "Update"],
      ["Update machines", [3, 0], async () => {
        await withShell(app, {});
        await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 4, away: false })`);
        await app.run(HOLD_THREADS);
        await updates(app);
        await app.until(`${AVAIL}?.dataset.secName === '0.3.0 for machines'`, 15_000);
        return click(AVAIL, "Update machines");
      }, "Update"],
    ]) {
      for (const n of counts) {
        step(`${what}: checking, then ${n} running`);
        const press = await open();
        await app.run(press);
        await app.until(STOOD);
        const before = await app.run(CHECKING);
        isChecking(before);
        isClose(`${what}, checking`, before);
        if (n === counts[0]) {
          step(`${what}: Cancel, and asked again while it still checks: it stands as it did`);
          await app.run(click(CONFIRM, "Cancel"));
          await app.until(`!${CONFIRM}`);
          await app.run(press);
          await app.until(STOOD);
          const reopened = await app.run(CHECKING);
          isChecking(reopened);
          assert.deepEqual([reopened.buttons, reopened.tall, reopened.gaps], [before.buttons, before.tall, before.gaps]);
        }
        assert.ok((await app.run(`__heldThreads(${J(ids.slice(0, n))})`)) > 0, "nothing was held");
        await app.until(`!${CONFIRM}.querySelector('.us-stops-wait')`, 10_000);
        const after = await app.run(CHECKING);
        assert.deepEqual([after.none, after.pressable], [!n, ["Cancel", ok]]);
        assert.equal(after.buttons, before.buttons, `${what}, ${n} running: its buttons moved`);
        isClose(`${what}, ${n} running`, after);
        if (n) assert.ok(after.tall > before.tall, `${what}, ${n} running: ${after.tall} of ${before.tall}`);
        else assert.equal(after.tall, before.tall, `${what}: nothing running takes the room the check did`);
        if (n) {
          step(`${what}: checking anew under it, its buttons still stay`);
          await app.run(`__heldThreads(${J([...ids.slice(0, n), NOT_IN])})`);
          await app.until(`!!${CONFIRM}.querySelector('.us-stops-wait')`);
          const anew = await app.run(CHECKING);
          isChecking(anew);
          assert.deepEqual([anew.buttons, anew.tall], [before.buttons, before.tall]);
        }

        await app.run(click(CONFIRM, "Cancel"));
        await app.until(`!${CONFIRM}`);
        // Nothing runs, and that is known by now: the app restarts at once, with nothing to ask.
        if (n || ok === "Restart") continue;
        step(`${what}: asked again once it is known, it is the same`);
        await app.run(press);
        await app.until(STOOD);
        const again = await app.run(CHECKING);
        assert.deepEqual([again.waits, again.none, again.tall, again.gaps, again.pressable], [false, true, after.tall, after.gaps, ["Cancel", ok]]);
      }
    }
  } finally {
    await app.close();
  }
});

test("An answer that does not come: after five seconds the confirm says so, and can be tried again or agreed to", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const ids = await app.run(`new Promise((done) => __pill.the().watchList({ kind: 'thread' }, (all) => all?.length >= 6 && done(all.slice(0, 6))))`);
    await withShell(app, { phase: "ready", version: "0.3.0" });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await app.run(HOLD_THREADS);
    await updates(app);
    await app.until(`${ownPhase} === 'ready'`, 15_000);
    const press = click(OWN, "Restart to update");
    const failed = `!!${CONFIRM}?.querySelector('.us-stops-fail')`;
    const onCancel = `document.activeElement === ${CONFIRM}.querySelector('[data-cancel]')`;
    const rename = (thread, title) => assert.ok(cmd(app.hub, "thread.rename", { thread, title }).result, title);
    // When it says so, from the press, by the page's own clock; and each time the line is told to look again.
    await app.run(`(() => {
      window.__took = 0, window.__looks = 0;
      const from = performance.now();
      new MutationObserver(() => { if (!window.__took && ${failed}) window.__took = performance.now() - from; }).observe(document.body, { childList: true, subtree: true });
      addEventListener('online', () => window.__looks++);
      ${press};
      return true;
    })()`);
    await app.until(STOOD);
    const before = await app.run(CHECKING);
    isChecking(before);
    await app.run(`(window.__said = ${CONFIRM}.querySelector('[role=status]'), true)`);

    step("the threads are in but one: the others change meanwhile, and the wait does not start over");
    await app.run(`__heldThreads(${J([...ids, NOT_IN])})`);
    for (let i = 0; i < 4; i++) {
      rename(ids[0], `Still going ${i}`);
      await sleep(800);
    }
    await app.until(failed, 15_000);
    const took = await app.run(`window.__took`);
    assert.ok(took >= 4_900 && took < 7_500, `said after ${Math.round(took)} ms`);
    const at = await app.run(CHECKING);
    assert.deepEqual([at.waits, at.none, at.says, at.pressable], [false, false, "Couldn't check what stops. Try again", ["Cancel", "Restart"]]);
    assert.deepEqual([at.buttons, at.tall], [before.buttons, before.tall], "it stands as it did while checking");
    isClose("not checked", at);
    assert.deepEqual(await app.run(`[...${CONFIRM}.querySelectorAll('[role=status], [role=alert], [aria-live]')].map((e) => e === window.__said)`), [true], "said once, in the region that was there");
    assert.deepEqual(await asked(app), [], "restarted before it was agreed to");

    step("Try again: it checks anew, the line is looked at, and focus stays in the window");
    await app.run(`(${button(CONFIRM, "Try again")}).focus()`);
    await app.run(click(CONFIRM, "Try again"));
    await app.until(`!!${CONFIRM}.querySelector('.us-stops-wait')`);
    const anew = await app.run(CHECKING);
    isChecking(anew);
    assert.equal(anew.buttons, before.buttons);
    assert.equal(await app.run(`window.__looks`), 1);
    await app.until(onCancel, 2_000).catch(async () => assert.fail(`focus is on ${await focusAt(app)}`));

    step("not in again; then the answer comes late, and takes its place");
    await app.until(failed, 15_000);
    await app.run(`(${button(CONFIRM, "Try again")}).focus()`);
    await app.run(`__heldThreads(${J(ids)})`);
    await app.until(`/Running threads.*and 2 more/.test(${CONFIRM}.textContent)`);
    const late = await app.run(CHECKING);
    assert.deepEqual([late.pressable, late.buttons], [["Cancel", "Restart"], before.buttons]);
    await app.until(onCancel, 2_000).catch(async () => assert.fail(`focus is on ${await focusAt(app)}`));
    assert.equal(await app.run(`${CONFIRM}.querySelector('.us-stops').parentElement === window.__said`), true, "the answer is said where the check was");

    step("counted again and the same, it is not said again: only the words that change are written");
    await app.run(`(() => { window.__wrote = []; new MutationObserver((all) => all.forEach((m) => window.__wrote.push((m.target.closest ? m.target : m.target.parentElement).className))).observe(window.__said, { childList: true, characterData: true, subtree: true }); return true; })()`);
    rename(ids[5], "Not among the four named");
    await app.until(`__pill.the().row('thread', ${J(ids[5])})?.title === 'Not among the four named'`);
    await app.run(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))`);
    assert.deepEqual(await app.run(`window.__wrote`), [], "the same words, written again");
    rename(ids[0], "Named first");
    await app.until(`/Named first/.test(${CONFIRM}.textContent)`);
    const wrote = await app.run(`window.__wrote`);
    assert.ok(wrote.length > 0 && wrote.every((c) => c === "us-row-s"), `written: ${wrote}`);

    step("not checked, it can be agreed to all the same");
    await app.run(`__heldThreads(${J([...ids, NOT_IN])})`);
    await app.until(failed, 15_000);
    await app.run(click(CONFIRM, "Restart"));
    await app.until(`__updater.state.phase === 'restarting'`, 5_000);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["restart"]);
  } finally {
    await app.close();
  }
});

test("Update agreed to with the hub out of reach: the confirm says so in the failed check's place, nothing is kept, and nothing starts once the hub is back", async (t) => {
  const app = await openApp({ signal: t.signal });
  const away = (yes) => fetch(`http://127.0.0.1:${app.port}/__demo/hub-away`, { method: "POST", body: J({ away: yes }) }).then((r) => assert.ok(r.ok));
  const line = (is) => app.until(`(__pill.the().status.line === 'open') === ${is}`, 30_000);
  const faults = `[...${CONFIRM}.querySelectorAll('.why')].map((e) => e.textContent.trim())`;
  const REFUSED = "Couldn't reach your hub. Try again.";
  const said = `[...document.querySelectorAll('.why')].filter((e) => e.textContent.trim() === ${J(REFUSED)}).length`;
  try {
    await withShell(app, null);
    // An offer to draw; its commands go to the hub, as the app's own do. What became of each is kept.
    await app.run(`__pill.fleet.fixture({ state: "available", toHub: true })`);
    await app.run(HOLD_THREADS);
    await app.run(`(() => {
      const p = __pill.the(), send = p.send;
      window.__starts = [];
      p.send = function (name, ...rest) {
        const out = send.call(p, name, ...rest);
        if (name === 'fleet.update_start') { const one = { said: null }; window.__starts.push(one); out.answer.then((a) => (one.said = a.ok ? 'done' : a.reason), (e) => (one.said = String(e))); }
        return out;
      };
      return true;
    })()`);
    await updates(app);
    await app.until(`!!${AVAIL}`, 15_000);
    await app.until(`__pill.the().status.waiting === 0`, 15_000);

    step("the hub out of reach: what stops cannot be checked");
    await away(true);
    await line(false);
    await app.run(click(AVAIL, "Update"));
    await app.until(STOOD);
    const before = await app.run(CHECKING);
    isChecking(before);
    await app.run(`(window.__said = ${CONFIRM}.querySelector('[role=status]'), true)`);
    await app.until(`!!${CONFIRM}.querySelector('.us-stops-fail')`, 15_000);
    const failed = await app.run(CHECKING);
    assert.deepEqual([failed.says, failed.pressable], ["Couldn't check what stops. Try again", ["Cancel", "Update"]]);

    step("Update: it says why in that line's place, and can be pressed again");
    await app.run(`(${button(CONFIRM, "Update")}).focus()`);
    await app.run(click(CONFIRM, "Update"));
    await app.until(`${faults}.includes(${J(REFUSED)})`, 10_000);
    const refused = await app.run(CHECKING);
    assert.deepEqual([refused.says, refused.pressable], [REFUSED, ["Cancel", "Update"]]);
    assert.deepEqual(await app.run(faults), [REFUSED], "one fault at a time");
    assert.equal(await app.run(said), 1, "said on the page behind it too");
    for (const at of [failed, refused]) assert.deepEqual([at.buttons, at.tall, at.gaps[1]], [before.buttons, before.tall, before.gaps[1]], "it stands as it did while checking");
    isClose("refused", refused);
    assert.deepEqual(await app.run(`[...${CONFIRM}.querySelectorAll('[role=status], [role=alert], [aria-live]')].map((e) => e === window.__said)`), [true], "said once, in the region that was there");

    step("pressed again, the same; nothing is kept to be sent");
    await app.run(click(CONFIRM, "Update"));
    await app.until(`window.__starts.length === 2 && window.__starts.every((s) => s.said) && ${faults}.includes(${J(REFUSED)})`, 10_000);
    assert.deepEqual(await app.run(`window.__starts.map((s) => s.said)`), ["offline", "offline"]);
    assert.equal(await app.run(`__pill.the().status.waiting`), 0, "an Update is kept for a later line");

    step("back: nothing starts by itself, and the confirm is still up to agree to");
    await away(false);
    await line(true);
    await sleep(1_500);
    assert.deepEqual(await app.run(`window.__starts.map((s) => s.said)`), ["offline", "offline"]);
    assert.equal(rows(app.hub, "workspace")[0]?.fleet ?? null, null, "an update started by itself");
    await app.run(click(CONFIRM, "Update"));
    await app.until(`!!window.__starts[2]?.said`, 10_000);
    const hubs = await app.run(`window.__starts[2].said`);
    assert.doesNotMatch(hubs, /^(offline|the line dropped)$/, "pressed on a line, it goes, and the hub answers");

    step("one whose answer was lost may have started: under way, there is nothing left to ask");
    await app.until(`!!${CONFIRM}`);
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await app.until(`!${CONFIRM}`, 5_000);
  } finally {
    await app.close();
  }
});

/** The release on offer with its button: not the section beside it that says a hub the desktop app updates is updated there. */
const OFFER = `${UPD}?.querySelector('section.upv:not([data-from-desktop])')`;

test("A confirm refused with the hub out of reach closes once an update has started, though it has ended or was cancelled by then; a word of an earlier one leaves it up", async (t) => {
  const app = await openApp({ signal: t.signal });
  const REFUSED = "Couldn't reach your hub. Try again.";
  const faults = (within) => `[...(${within}?.querySelectorAll('.why, .us-stops-fail') ?? [])].map((e) => e.textContent.trim())`;
  const drawn = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))`;
  try {
    await withShell(app, null);
    await updates(app);
    await app.until(`__pill.the().status.waiting === 0`, 15_000);
    await fetch(`http://127.0.0.1:${app.port}/__demo/hub-away`, { method: "POST", body: J({ away: true }) }).then((r) => assert.ok(r.ok));
    await app.until(`__pill.the().status.line !== 'open'`, 30_000);
    const machines = { desktopManaged: true, nodes: 4, away: false };
    // An earlier update the row keeps beside the release on offer: cancelled, and with `finish` said to be done.
    const earlier = { state: "cancelled", hubSkipped: "no_watchdog" };
    for (const [what, opens, before, after] of [
      ["the first, done by then", "Update", { state: "available" }, { state: "done" }],
      ["the first, cancelled by then", "Update", { state: "available" }, { state: "cancelled" }],
      ["one after an earlier, done by then", "Update", earlier, { state: "done" }],
      ["one after an earlier, cancelled by then", "Update", earlier, { state: "cancelled" }],
      ["the machines' alone, done by then", "Update machines", { state: "available", ...machines }, { state: "done", ...machines }],
    ]) {
      step(what);
      await app.run(`__pill.fleet.fixture(${J({ ...before, toHub: true })})`);
      await app.until(`(${OFFER} && ${button(OFFER, opens)})?.disabled === false`, 15_000);
      await app.run(click(OFFER, opens));
      await app.until(`(${CONFIRM} && ${button(CONFIRM, "Update")})?.disabled === false`, 15_000);
      await app.run(click(CONFIRM, "Update"));
      await app.until(`${faults(CONFIRM)}.includes(${J(REFUSED)})`, 10_000);
      if (before === earlier) {
        await app.run(`__pill.fleet.finish()`);
        await app.run(drawn);
        assert.deepEqual(await app.run(faults(CONFIRM)), [REFUSED], `${what}: closed, or its refusal gone, by a word of the earlier one`);
      }
      await app.run(`__pill.fleet.fixture(${J({ ...after, toHub: true })})`);
      await app.until(`!${CONFIRM}`, 5_000).catch(() => assert.fail(`${what}: it still asks`));
      await app.run(drawn);
      assert.deepEqual(await app.run(faults("document")), [], `${what}: its refusal is left on the page`);
    }
  } finally {
    await app.close();
  }
});

test("A confirm opened anew says nothing of what was refused before it: Update, Update machines and Cancel", async (t) => {
  const app = await openApp({ signal: t.signal });
  const away = (yes) => fetch(`http://127.0.0.1:${app.port}/__demo/hub-away`, { method: "POST", body: J({ away: yes }) }).then((r) => assert.ok(r.ok));
  const REFUSED = "Couldn't reach your hub. Try again.";
  const faults = (within) => `[...(${within}?.querySelectorAll('.why, .us-stops-fail') ?? [])].map((e) => e.textContent.trim())`;
  const pressable = (within, words) => app.until(`(${within} && ${button(within, words)})?.disabled === false`, 15_000);
  try {
    await withShell(app, null);
    await updates(app);
    await app.until(`__pill.the().status.waiting === 0`, 15_000);
    await away(true);
    await app.until(`__pill.the().status.line !== 'open'`, 30_000);
    for (const [opens, offer] of [
      ["Update", { state: "available" }],
      ["Update machines", { state: "available", desktopManaged: true, nodes: 4, away: false }],
    ]) {
      step(`${opens}: agreed to, and the confirm closed before the refusal comes: the page says it`);
      await app.run(`__pill.fleet.fixture(${J({ ...offer, toHub: true })})`);
      await pressable(OFFER, opens);
      await app.run(click(OFFER, opens));
      await pressable(CONFIRM, "Update");
      await app.run(click(CONFIRM, "Update"));
      await app.run(click(CONFIRM, "Cancel"));
      await app.until(`!${CONFIRM} && ${faults("document")}.includes(${J(REFUSED)})`, 10_000);
      await pressable(OFFER, opens);

      step(`${opens}: opened anew, it is said nowhere`);
      await app.run(click(OFFER, opens));
      await pressable(CONFIRM, "Update");
      assert.deepEqual(await app.run(faults("document")), [], `${opens}: an old refusal is in the new confirm`);
      await app.run(click(CONFIRM, "Cancel"));
      await app.until(`!${CONFIRM}`);
    }

    step("Cancel: a Pause the hub refused is said on the page, not in the confirm");
    await away(false);
    await app.until(`__pill.the().status.line === 'open'`, 30_000);
    await app.run(`__pill.fleet.fixture({ state: "rolling", toHub: true })`);
    await pressable(ROLL, "Pause");
    await app.run(click(ROLL, "Pause"));
    await app.until(`${faults("document")}.length === 1`, 10_000);
    await pressable(ROLL, "Cancel");
    await app.run(click(ROLL, "Cancel"));
    await app.until(`!!${CONFIRM}`);
    assert.deepEqual(await app.run(faults("document")), [], "Cancel: an old refusal is in the new confirm");
  } finally {
    await app.close();
  }
});

test("Under a finger, Try again is as wide as its word in every language, and a finger's width to press", async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "i18n_chinese" }, () => openApp({ width: 834, height: 1194, hover: false, signal: t.signal }));
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value })) });
    for (const [locale, lang, update, words] of [["en", "en", "Update", "Try again"], ["zh-CN", "zh-Hans", "更新", "重试"], ["zh-TW", "zh-Hant", "更新", "再試一次"]]) {
      step(locale);
      cmd(app.hub, "member.set_ui_prefs", { locale });
      await app.until(`document.documentElement.lang === ${J(lang)}`, 20_000);
      await withShell(app, null);
      await app.until(`document.documentElement.lang === ${J(lang)}`, 20_000);
      await app.run(`__pill.fleet.fixture({ state: "available" })`);
      await app.run(HOLD_THREADS);
      await app.run(`(location.hash = '#/settings/updates', true)`);
      const offer = `document.querySelector('.us-page section.upv')`;
      await app.until(`!!${offer} && !!${button(offer, update)}`, 15_000);
      await app.run(click(offer, update));
      await app.until(`!!${CONFIRM}?.querySelector('.us-stops-fail .lk')`, 20_000);
      await app.until(STOOD);
      const at = await app.run(`(() => {
        const p = ${CONFIRM}.querySelector('.us-stops-fail'), lk = p.querySelector('.lk'), box = lk.getBoundingClientRect(), cancel = ${CONFIRM}.querySelector('[data-cancel]').getBoundingClientRect();
        const ink = (n) => { const r = document.createRange(); r.selectNodeContents(n); return r.getBoundingClientRect(); };
        const a = getComputedStyle(lk, '::after'), px = (v) => parseFloat(v);
        return { says: lk.textContent.trim(), coarse: matchMedia('(pointer: coarse)').matches, box: box.width, word: ink(lk).width, apart: ink(lk).left - ink(p.firstChild).right, tap: [box.width - px(a.left) - px(a.right), box.height - px(a.top) - px(a.bottom)], over: box.bottom - px(a.bottom) - cancel.top };
      })()`);
      assert.deepEqual([at.says, at.coarse], [words, true]);
      assert.ok(Math.abs(at.box - at.word) <= 1, `${locale}: wider than its word: ${J(at)}`);
      assert.ok(at.apart >= 0 && at.apart <= 6, `${locale}: it stands apart from its sentence: ${J(at)}`);
      assert.ok(at.tap[0] >= 43.5 && at.tap[1] >= 43.5, `${locale}: too small for a finger: ${J(at)}`);
      assert.ok(at.over <= 0, `${locale}: its reach lies over Cancel: ${J(at)}`);
      // How wide the word is drawn is the machine's fonts' to say: set tight, it is as narrow as any of them draws it.
      const tight = await app.run(`(() => {
        const lk = ${CONFIRM}.querySelector('.us-stops-fail .lk');
        lk.style.letterSpacing = '-9px';
        const a = getComputedStyle(lk, '::after'), box = lk.getBoundingClientRect().width, tap = box - parseFloat(a.left) - parseFloat(a.right);
        lk.style.letterSpacing = '';
        return { box, tap };
      })()`);
      assert.ok(tight.box < 26 && tight.tap >= 43.5, `${locale}: a narrow word is too small for a finger: ${J(tight)}`);
    }
  } finally {
    await app.close();
  }
});

test("On a page left taller than the window, as an iPad's home-screen app turned can be, a confirm that checks stands in what can be seen", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const ids = await app.run(`new Promise((done) => __pill.the().watchList({ kind: 'thread' }, (all) => all?.length >= 3 && done(all.slice(0, 3))))`);
    await withShell(app, { phase: "ready", version: "0.3.0" });
    await app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0 })`);
    await app.run(HOLD_THREADS);
    await updates(app);
    await app.until(`${ownPhase} === 'ready'`, 15_000);
    // What `viewport.ts` says then: the shell is as tall as the window, the page is not. Over its own word, which it
    // takes off again here, where the two are as tall.
    await app.run(`(document.head.insertAdjacentHTML('beforeend', '<style>:root{--app-h:834px !important}</style>'), true)`);
    await app.run(click(OWN, "Restart to update"));
    await app.until(STOOD);
    const stands = () => app.run(`(() => { const r = ${CONFIRM}.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, page: innerHeight, seen: getComputedStyle(document.documentElement).getPropertyValue('--app-h').trim() }; })()`);
    const at = await stands();
    assert.deepEqual([at.page, at.seen], [1194, "834px"]);
    assert.ok(Math.abs(834 - at.bottom - at.top) <= 1, `in the middle of what can be seen: ${J(at)}`);
    await app.run(`__heldThreads(${J(ids)})`);
    await app.until(`!${CONFIRM}.querySelector('.us-stops-wait')`);
    const after = await stands();
    assert.ok(after.bottom === at.bottom && after.top < at.top && after.top >= 12, `its foot stays and it grows upwards: ${J([at, after])}`);
  } finally {
    await app.close();
  }
});

test("With no thread running, the desktop app's toast restarts at once", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    await withShell(app, { phase: "ready", version: "0.3.0" });
    assert.equal(rows(app.hub, "thread").filter((r) => r.state === "running").length, 0);
    await toastUp(app, "0.3.0 ready", 15_000);
    await pressToast(app, "0.3.0 ready", "Restart");
    await app.until(`__updater.state.phase === 'restarting'`, 5_000);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["restart"]);
  } finally {
    await app.close();
  }
});

/** The section of the desktop app's update, on any other screen of its hub. */
const THEIRS = `${UPD}?.querySelector('section[data-desktop-remote]')`;
const theirsPhase = `${THEIRS}?.dataset.desktopRemote`;

test("On any other screen of its hub, the desktop app's update waits for a restart in every place that says updates, and its owner restarts it from there", async (t) => {
  const app = await openApp({ signal: t.signal });
  const of = (desktopUpdate, more = {}) => app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0, ${desktopUpdate ? `desktopUpdate: ${J(desktopUpdate)}, ` : ""}...${J(more)} })`);
  try {
    step("a hub that says nothing of it: available, and updated in the desktop app");
    await of(null);
    await toastUp(app, "0.3.0 is available");
    await updates(app);
    await app.until(`!!${UPD}.querySelector('section[data-from-desktop]')`, 10_000);
    assert.equal(await app.run(`!!${THEIRS}`), false);
    await close(app);

    step("it downloads: no more available, and how far it is");
    await of({ phase: "downloading", downloaded_bytes: 206_000_000 });
    await app.until(`![...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].some((c) => /is available/.test(c.textContent))`, 5_000);
    await updates(app);
    await app.until(`${theirsPhase} === 'downloading'`);
    assert.equal(await app.run(`${THEIRS}.querySelector('.us-sec-h h2').textContent`), "Update to 0.3.0");
    assert.deepEqual(await app.run(`[${THEIRS}.querySelector('[data-bytes]').textContent, ${THEIRS}.querySelector('[data-pct]').textContent]`), ["206 MB / 490 MB", "42%"]);
    assert.equal(await app.run(`!!${UPD}.querySelector('section[data-from-desktop]')`), false, "said twice");
    assert.deepEqual(await app.run(buttons(THEIRS)), []);

    step("ready: the page says so, with its notes folded and one main action");
    await of({});
    await app.until(`${theirsPhase} === 'ready'`);
    assert.equal(await app.run(`${THEIRS}.querySelector('.us-sec-h h2').textContent`), "0.3.0 ready");
    assert.deepEqual(await app.run(names(THEIRS)), ["Status", "On desktop quit", "Interrupts"]);
    assert.deepEqual([await app.run(value(THEIRS, "Status")), await app.run(value(THEIRS, "On desktop quit"))], ["Pending restart", "Installs automatically"]);
    assert.deepEqual(await app.run(buttons(THEIRS)), ["Restart to update"]);
    assert.equal(await app.run(`${THEIRS}.querySelector('details[data-notes]').open`), false);
    assert.match(await app.run(`${THEIRS}.querySelector('details[data-notes]').textContent`), /Faster switching/);
    await noToast(app, "0.3.0 ready");
    await noDot(app, UPD);

    step("Settings' list counts it, Places and Health say it, and nothing is said to be wrong");
    await app.run(`(location.hash = '#/settings', true)`);
    await listed(app, "0.3.0 · Pending restart");
    for (const [at, row] of [["places", "the hub's row in the list"], ["places/hub", "Updates on the hub's own page"]]) {
      await app.run(`(location.hash = '#/settings/${at}', true)`);
      await app.until(`location.hash === '#/settings/${at}' && [...document.querySelectorAll('.us-page .us-row')].some((r) => /0\\.3\\.0 · Pending restart/.test(r.textContent))`, 10_000).catch((e) => assert.fail(`${row}: ${e.message}`));
    }
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    assert.deepEqual(await app.run(`(() => { const m = document.querySelector('.sft .hm'); return [m.classList.contains('bad'), m.classList.contains('sync') || /offline/.test(m.title)]; })()`).then(([, said]) => said), true);
    await app.run(`document.querySelector('.sft .hm').click()`);
    const row = `document.querySelector('.hp [data-desktop-update]')`;
    await app.until(`!!${row}`);
    assert.deepEqual(await app.run(`[${row}.querySelector('.n').textContent, ${row}.querySelector('.v').textContent, ${row}.classList.contains('bad'), ${row}.querySelector('button').textContent.trim()]`), ["Pill", "0.3.0 · Pending restart", false, "Restart"]);

    step("Restart there, threads running: Updates asks first, with what stops");
    await app.run(`${row}.querySelector('button').click()`);
    await app.until(`location.hash === '#/settings/updates' && ${CONFIRM}?.querySelector('h2')?.textContent === 'Restart to update?'`, 15_000);
    assert.match(await app.run(`${CONFIRM}.textContent`), /Desktop app reopens on 0\.3\.0\..*Running threads/);
    assert.deepEqual(await sent(app), [], "asked before it was agreed to");
    await app.run(click(CONFIRM, "Cancel"));
    await app.until(`!${CONFIRM}`);

    step("its toast over Home stays, and restarts it the same way; put off, only the lists say it");
    await close(app);
    await toastUp(app, "0.3.0 ready");
    await toastUp(app, "Pending restart");
    await noToast(app, "is available");
    await pressToast(app, "0.3.0 ready", "Restart");
    await app.until(`location.hash === '#/settings/updates' && !!${CONFIRM}`, 15_000);
    await app.run(click(CONFIRM, "Restart"));
    await app.until(`${theirsPhase} === 'restarting' && !${CONFIRM}`, 15_000);
    assert.deepEqual(await sent(app), [{ name: "fleet.desktop_restart", args: {} }]);
    assert.deepEqual(await app.run(buttons(THEIRS)), []);
  } finally {
    await app.close();
  }
});

/** The window the countdown to a restart is said in, and the toast in its place. */
const COUNTDOWN = `document.querySelector('.u-sheet.dcd')`;
const counts = `/^(Desktop app restarts in|Restarting)/.test(${COUNTDOWN}?.querySelector('#dcd-in')?.textContent ?? '')`;
const seconds = `Number(${COUNTDOWN}?.querySelector('[data-seconds]')?.textContent.replace('s', ''))`;

test("The owner updates the desktop app from another screen: asked first while threads run, then a countdown that is called off or cut short", async (t) => {
  const app = await openApp({ signal: t.signal });
  const of = (desktopUpdate, more = {}) => app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0, desktopUpdate: ${J(desktopUpdate)}, ...${J(more)} })`);
  try {
    step("available: Update, where it goes, and that it restarts");
    await of({ phase: "available" });
    await updates(app);
    await app.until(`${theirsPhase} === 'available'`, 10_000);
    assert.equal(await app.run(`${THEIRS}.querySelector('.us-sec-h h2').textContent`), "0.3.0 available");
    assert.deepEqual(await app.run(names(THEIRS)), ["Installs on", "Size", "Restart", "Interrupts"]);
    assert.deepEqual([await app.run(value(THEIRS, "Installs on")), await app.run(value(THEIRS, "Restart"))], ["Desktop app", "30s after download"]);
    assert.deepEqual(await app.run(buttons(THEIRS)), ["Update"]);
    assert.equal(await app.run(`!!${UPD}.querySelector('section[data-from-desktop]')`), false, "said twice");

    step("threads run: asked first, with what stops");
    await app.run(click(THEIRS, "Update"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Update to 0.3.0?'`, 10_000);
    assert.match(await app.run(`${CONFIRM}.textContent`), /Desktop app restarts 30s after download\..*Running threads/);
    assert.deepEqual(await sent(app), []);
    await app.run(click(CONFIRM, "Update"));

    step("ready: a window counts down, its seconds going, and the pending toast stays away");
    await app.until(`${counts} && ${seconds} > 20`, 15_000);
    assert.deepEqual(await sent(app), [{ name: "fleet.desktop_update", args: {} }]);
    assert.equal(await app.run(`${COUNTDOWN}.querySelector('h2').textContent`), "Restarting to install 0.3.0");
    assert.match(await app.run(`${COUNTDOWN}.querySelector('[data-interrupts]').textContent`), /^\d+ running threads?$/);
    assert.deepEqual(await app.run(buttons(COUNTDOWN)), ["Cancel", "Restart now"]);
    assert.equal(await app.run(`${COUNTDOWN}.querySelector('.dcd-r > span').textContent`), "Desktop app restarts in", "read as this browser's own");
    const [no, yes] = await app.run(`[...${COUNTDOWN}.querySelectorAll('.u-sheet-f > .u-btn')].map((b) => Math.round(b.getBoundingClientRect().width))`);
    assert.equal(no, yes, "one width each");
    assert.equal(await app.run(`${COUNTDOWN}.contains(document.activeElement) && document.activeElement.tagName !== 'BUTTON'`), true, "a key meant for the page would press a button");
    const first = await app.run(seconds);
    await app.until(`${seconds} < ${first}`, 5_000);
    await noToast(app, "0.3.0 ready");

    step("put away, it still comes: a toast says so, with its Cancel");
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await toastUp(app, "Restarting to install 0.3.0");
    await toastUp(app, "Desktop app restarts in ");
    assert.equal(await app.run(`!!${COUNTDOWN}?.checkVisibility()`), false);
    assert.equal((await sent(app)).length, 1, "put away is not called off");

    step("its toast put away too, Updates still has a Cancel, in the place of Restart to update");
    await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => /Restarting to install/.test(c.textContent)).querySelector('.u-toast-x').click()`);
    await noToast(app, "Restarting to install");
    assert.match(await app.run(value(THEIRS, "Status")), /^Restarting in \d+s$/);
    assert.deepEqual(await app.run(buttons(THEIRS)), ["Cancel"]);

    step("called off: it waits for a restart again, without a toast to say so here; a second click of the same press restarts nothing");
    await app.run(`new Promise((done) => {
      const at = performance.now();
      ${button(THEIRS, "Cancel")}.click();
      const again = () => {
        const restart = ${button(THEIRS, "Restart to update")};
        if (restart) restart.click();
        if (restart || performance.now() - at > 500) return done(!!restart);
        requestAnimationFrame(again);
      };
      again();
    })`);
    await app.until(`!!${button(THEIRS, "Restart to update")}`, 10_000);
    assert.equal(await app.run(`!!${CONFIRM}`), false);
    await app.until(`${value(THEIRS, "Status")} === 'Pending restart'`, 10_000);
    assert.deepEqual((await sent(app)).map((c) => c.name), ["fleet.desktop_update", "fleet.desktop_cancel_restart"]);
    await noToast(app, "Restarting to install");
    await close(app);
    await sleep(600);
    await noToast(app, "0.3.0 ready");

    step("Restart now goes at once, with no second question");
    await of({ restart_at: Date.now() + 30_000, updated_at_ms: Date.now() });
    await app.until(counts, 10_000);
    await app.run(click(COUNTDOWN, "Restart now"));
    for (let i = 0; i < 50 && !(await sent(app)).length; i++) await sleep(100);
    assert.deepEqual(await sent(app), [{ name: "fleet.desktop_restart", args: {} }]);
    await app.until(`!${COUNTDOWN}?.checkVisibility()`, 10_000);
  } finally {
    await app.close();
  }
});

test("In the desktop app its own countdown is its shell's to call off, and one begun while the person types waits in a toast", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    await app.run(`__pill.fleet.fixture({ state: "none" })`);
    await withShell(app, { phase: "ready", version: "0.3.0", bytes_total: 490_000_000 });
    await toastUp(app, "0.3.0 ready", 15_000);

    step("typing: no window over the words");
    await app.run(`(() => { const i = Object.assign(document.createElement('input'), { id: 'typed', type: 'text' }); document.body.append(i); i.focus(); return true; })()`);
    await move(app, { restart_at: Date.now() + 30_000 });
    await toastUp(app, "Restarting to install 0.3.0");
    await noToast(app, "0.3.0 ready");
    await sleep(1_500);
    assert.equal(await app.run(`!!${COUNTDOWN}?.checkVisibility()`), false);
    assert.equal(await app.run(`document.activeElement.id`), "typed");

    step("done typing: the window, with nothing to interrupt left out");
    await app.run(`(document.querySelector('#typed').remove(), true)`);
    await app.until(counts, 10_000);
    await noToast(app, "Restarting to install");
    assert.equal(await app.run(`!!${COUNTDOWN}.querySelector('[data-interrupts]')`), false);
    await app.run(click(COUNTDOWN, "Cancel"));
    await app.until(`__updater.state.restart_at === null && !${COUNTDOWN}?.checkVisibility()`, 10_000);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["cancelRestart"]);
    await sleep(600);
    await noToast(app, "0.3.0 ready");

    step("asked for again: Restart now is the shell's too");
    await move(app, { restart_at: Date.now() + 30_000 });
    await app.until(counts, 10_000);
    assert.equal(await app.run(`${COUNTDOWN}.querySelector('.dcd-r > span').textContent`), "Restarting in", "here it is this app");
    await app.run(click(COUNTDOWN, "Restart now"));
    await app.until(`__updater.state.phase === 'restarting' && !${COUNTDOWN}?.checkVisibility()`, 10_000);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["cancelRestart", "restart"]);

    step("counting down over Updates: its button there is Cancel");
    await move(app, { phase: "available", restart_at: null });
    await updates(app);
    await move(app, { phase: "ready", restart_at: Date.now() + 30_000 });
    await app.until(`!!${button(OWN, "Cancel")}`, 10_000);
    assert.equal(await app.run(`!!${button(OWN, "Restart to update")}`), false);
    await app.run(click(OWN, "Cancel"));
    await app.until(`__updater.state.restart_at === null && !!${button(OWN, "Restart to update")}`, 10_000);
    assert.deepEqual((await asked(app)).map(([n]) => n), ["cancelRestart", "restart", "cancelRestart"]);
    await close(app);

    step("connected to another computer's hub, this app still says that it restarts, and that nothing there stops for it");
    await move(app, { phase: "available", restart_at: null });
    await connected(app);
    await move(app, { phase: "ready", restart_at: Date.now() + 30_000 });
    await app.until(counts, 10_000);
    assert.equal(await app.run(`!!${COUNTDOWN}.querySelector('[data-interrupts]')`), false);
  } finally {
    await app.close();
  }
});

test("The desktop app's update that cannot be restarted into from here says why, and offers no restart that would be refused", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  const of = (desktopUpdate, more = {}) => app.run(`__pill.fleet.fixture({ state: "available", desktopManaged: true, nodes: 0, desktopUpdate: ${J(desktopUpdate)}, ...${J(more)} })`);
  try {
    step("this version still settling: the toast says so and leads to Updates, once");
    await of({ can_restart: false, unproven: true });
    await toastUp(app, "Settling after last update");
    await pressToast(app, "0.3.0 ready", "View update");
    await app.until(`location.hash === '#/settings/updates' && ${theirsPhase} === 'ready'`, 15_000);
    assert.equal(await app.run(value(THEIRS, "Restart")), "Settling after last update");
    assert.equal(await app.run(`${button(THEIRS, "Restart to update")}.disabled`), true);
    await close(app);
    await sleep(600);
    await noToast(app, "0.3.0 ready");

    step("settled: it is said again, and restarts at once with no thread running");
    await of({});
    await toastUp(app, "0.3.0 ready");
    await pressToast(app, "0.3.0 ready", "Restart");
    for (let i = 0; i < 50 && !(await sent(app)).length; i++) await sleep(100);
    assert.deepEqual(await sent(app), [{ name: "fleet.desktop_restart", args: {} }]);

    step("refused: why, in the app's own words, and Updates opens");
    await of({}, { refuse: "Not restarted: this version is still settling after the last update" });
    await toastUp(app, "0.3.0 ready");
    await pressToast(app, "0.3.0 ready", "Restart");
    await toastUp(app, "Last update still finishing");
    await app.until(`location.hash === '#/settings/updates'`);

    step("installed by a package manager: no button, and why");
    await of({ can_restart: false, install_mode: "package_manager" });
    await app.until(`${value(THEIRS, "Restart")} === 'Package manager'`);
    assert.deepEqual(await app.run(buttons(THEIRS)), []);
    assert.deepEqual(await app.run(names(THEIRS)), ["Status", "Restart"]);

    step("it did not go: why, and where a build is had by hand");
    await of({ phase: "error", can_restart: false, fault: "verify_failed" });
    await app.until(`${theirsPhase} === 'error'`);
    assert.equal(await app.run(value(THEIRS, "Reason")), "Failed verification");
    assert.equal(await app.run(`${THEIRS}.querySelector('a').href`), "https://pill.dev/download");
  } finally {
    await app.close();
  }
});
