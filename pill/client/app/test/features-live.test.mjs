// The gated parts of the app (`src/features.ts`) on the real hub, in Chrome: what a hub does not say it offers is
// nowhere on the screen and nothing of it is asked for. The same walk on four hubs: a Stable one told to leave
// these parts out (`PILL_HUB_FEATURES`); a Stable one and a Redpill one told nothing, which say them and none unfinished
// (`FeatureStage::Hidden`); and one told to by name. Then one page, open all the while, as its hub is told to offer them
// and then to leave them out again.
//   Inbox History: its link on a desktop and a phone, its address (opened cold too, before any welcome), what an ask
//   opened there is, and search's Go to.
//   Background auto-compact: its switch on a harness's page, beside Code mode, which is never gated.
//   Data sources: a View's menu, the lease opened as the View mounts, and a slot bound to Kept in Pill on the sheet, its
//   rows then answered to the View's own call.
//   A project's folders by machine: the Folders section on its settings page.
//   Terminal: its screen at its address, which is Home's where it is not offered.
//   Signatures: whether a thread with a Deliverable, and the Deliverable opened, ask where its envelope stands.
//
//   CHROME=… node --test test/features-live.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, rows, seedDeliverables } from "./deliverables-seed.mjs";
import { hubTable, saidAt } from "./product-features.mjs";
import { viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// What the walk looks at. Signatures (no e-signature integration to connect yet) are unfinished: said by a hub told to by
// name, and by no other. The Terminal is said on Redpill.
const GATED = ["inbox_history", "background_compaction", "view_data_contracts", "sent_folder_machines", "deliverable_signature_status", "terminal"];
for (const [id, stage] of [["terminal", "Redpill"], ["deliverable_signature_status", "Hidden"]]) assert.equal(hubTable().find((f) => f.id === id)?.stage, stage, id);
// Those of them every hub offers, and what tells one to leave them out.
const WALKED = GATED.filter((id) => saidAt("Stable").includes(`feat:${id}`));
const LEFT_OUT = { PILL_HUB_FEATURES: WALKED.map((id) => `-${id}`).join(",") };
const saidWithout = saidAt("Stable").filter((f) => !WALKED.includes(f.slice("feat:".length)));

/** The app on a demo hub started with `env` more. */
async function appOn(t, env, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    return await openApp({ width: 1440, height: 900, ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** What of each gated part is on the screen, and which of its reads were sent. */
async function walk(app) {
  const said = {};
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
  said.features = await app.run("(__pill.the().status.features ?? []).filter((f) => f.startsWith('feat:'))");
  await app.run(`(() => { const p = __pill.the(); const read = p.read; window.__asked = []; window.__slotRead = []; p.read = (name, ...rest) => { window.__asked.push(name); const got = read.call(p, name, ...rest); if (name === 'view_contract.read') got.then((r) => window.__slotRead.push(r?.ok === true), () => {}); return got; }; return true; })()`);
  const asked = (name) => app.run(`window.__asked.filter((n) => n === ${J(name)}).length`);
  const go = (project, screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);

  // A Deliverable on its card in its thread, then on a page of its own: where its signature stands is asked, or never.
  const w = seedDeliverables(app.hub);
  await go(w.project, { kind: "thread", id: w.thread });
  await app.until(`!!document.querySelector(${J(`.dlc[data-deliverable="${w.deliverable}"]`)})`, 20_000);
  await sleep(700);
  await go(w.project, { kind: "deliverable", id: w.deliverable });
  await app.until("!!document.querySelector('.dlv > .dlv-bar .dlv-rev')", 20_000);
  await sleep(700);

  // Inbox History: its link, then its address opened by hand, with an ask in it.
  await go(null, { kind: "needs" });
  await app.until("!!document.querySelector('.main.akn')", 20_000);
  await sleep(300);
  said.historyLink = await app.run("!!document.querySelector('.ih-link')");
  await app.run("(location.hash = '#/inbox/history', true)");
  await app.until("!!document.querySelector('.main.ih, .main.akn')", 20_000);
  await sleep(700);
  said.historyPage = await app.run("document.querySelector('.main.ih') ? 'history' : document.querySelector('.main.akn') ? 'inbox' : 'nothing'");
  said.historyReads = (await asked("inbox.history")) > 0;

  // An ask opened from what is drawn there: beside the Inbox's list (its groups unfolded), or in place of History, a
  // page of its own.
  if (said.historyPage === "inbox") {
    await app.run("([...document.querySelectorAll('.main.akn .gp h2 button[aria-expanded=false]')].forEach((b) => b.click()), true)");
  }
  const row = "document.querySelector('.main.akn .akrl > li[data-ask-id]:not(.akd-st) > .ar, .main.ih .ih-row[data-kind=ask]')";
  await app.until(`!!${row}`, 20_000);
  await app.run(`(${row}.click(), true)`);
  await app.until("/\\/inbox\\/ask_/.test(location.hash) && !!document.querySelector('.main.akv')", 20_000);
  await sleep(300);
  said.askBesideList = await app.run("!!document.querySelector('.main.akn .akrl')");

  // Search's Go to, on the words both screens begin with.
  await app.run("(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true })), true)");
  await app.until("!!document.querySelector('.srw input[aria-label=Search]')", 10_000);
  await app.run("(document.querySelector('.srw input[aria-label=Search]').focus(), true)");
  await app.send("Input.insertText", { text: "inbox" });
  await app.until("[...document.querySelectorAll('.srw [role=option] .rn')].some((n) => n.textContent.trim().startsWith('Inbox'))", 10_000);
  await sleep(300);
  said.search = await app.run("[...new Set([...document.querySelectorAll('.srw [role=option] .rn')].map((n) => (n.firstChild?.textContent ?? '').trim()).filter((n) => n === 'Inbox' || n === 'Inbox history'))].sort()");
  await app.run("(document.querySelector('.srw input[aria-label=Search]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)");

  // A harness's page: Behavior's switches.
  await app.run("(location.hash = '#/settings/models/claude-code', true)");
  await app.until("!!document.querySelector('.us-page .hx-beh [role=switch]')", 20_000);
  await sleep(300);
  said.behavior = await app.run("[...document.querySelectorAll('.us-page .hx-beh .u-toggle-n')].map((n) => n.textContent.trim())");

  // A project's settings page: its Folders section, after Places, which every hub shows.
  await app.run(`(location.hash = ${J(`#/settings/projects/${w.project}`)}, true)`);
  await app.until("document.querySelectorAll('.main .pjp .ppl .ppu > .ppr').length > 0", 20_000);
  await sleep(300);
  said.projectFolders = await app.run("!!document.querySelector('.pjp section[data-sec-name=\"Folders\"]')");

  // A View with a Data Contract slot: its menu, and its lease.
  cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "gate-tasks", title: "Gate tasks", icon: "terminal", html: SLOT_VIEW, contracts: [{ slot: "tasks", contract: "work.items@1", mode: "read_only", fallback: "project_store" }] });
  const view = rows(app.hub, "sidebar_page").find((r) => r.slug === "gate-tasks");
  assert.equal(view?.contracts?.length, 1, "the View has a slot");
  await go(w.project, { kind: "view", slug: "gate-tasks" });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 30_000);
  await sleep(500);
  // Primed as it mounted, and asked for by the page itself (`pill.contract`).
  said.leases = (await asked("view_contract.open")) > 0;
  await app.run("(document.querySelector('[aria-label=\"View actions\"]').click(), true)");
  await app.until("document.querySelectorAll('.u-menu .u-menu-i').length > 0", 10_000);
  const items = await app.run("[...document.querySelectorAll('.u-menu .u-menu-i .u-menu-l')].map((n) => n.textContent.trim())");
  assert.ok(items.includes("About this view"), `the View's menu: ${J(items)}`);
  said.dataSources = items.includes("Data sources");
  if (said.dataSources) {
    // Bound on the sheet, as a member does: the View hears its slot change and its own call is answered with rows.
    assert.deepEqual(await app.run("window.__slotRead.filter(Boolean)"), [], "nothing answered while the slot is unbound");
    await app.run("([...document.querySelectorAll('.u-menu .u-menu-i')].find((n) => n.querySelector('.u-menu-l')?.textContent.trim() === 'Data sources').click(), true)");
    const kept = "[...document.querySelectorAll('.vw-sources .vw-pick')].find((b) => b.querySelector('.vw-ln')?.textContent.trim() === 'Kept in Pill')";
    await app.until(`!!${kept}`, 15_000);
    await app.run(`(${kept}.click(), true)`);
    await app.until(`${kept}?.getAttribute('aria-current') === 'true'`, 15_000);
    await app.until("window.__slotRead.includes(true)", 15_000);
  } else {
    await app.run("(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)");
    await sleep(500);
  }
  said.slotAnswered = await app.run("window.__slotRead.includes(true)");
  // The Terminal's address: its screen, or Home where it is not offered.
  await go(null, { kind: "terminal" });
  said.terminalPage = await app.until("!!document.querySelector('.tm-host')", 5_000).then(() => true, () => false);
  // Over the whole walk: signatures asked for by the thread and the Deliverable opened, slots by the View.
  said.signatureReads = (await asked("deliverables.signature_status")) > 0;
  said.slotReads = await app.run("window.__asked.some((n) => n.startsWith('view_contract.'))");

  // Inbox History's address opened cold: the app is up from its kept copy before the hub's welcome says anything.
  await app.run("(location.hash = '#/inbox/history', true)");
  await app.renew();
  await app.until("__pill.the().status.caughtUp === true && !!document.querySelector('.main.ih, .main.akn')", 30_000);
  await sleep(700);
  said.coldHistoryPage = await app.run("document.querySelector('.main.ih') ? 'history' : document.querySelector('.main.akn') ? 'inbox' : 'nothing'");

  // The phone's Inbox.
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await go(null, { kind: "needs" });
  await app.until("!!document.querySelector('.mbi-page, .mbi')", 20_000);
  await sleep(500);
  said.phoneHistoryLink = await app.run("!!document.querySelector('.ih-link')");
  return said;
}

// Its page asks for a slot itself as it starts and each time the slot changes, whatever the app does for it.
const SLOT_VIEW = viewHtml("Gate tasks", [["Open", "4"]]).replace("pill.ready();</script>", 'const ask = () => void pill.contract.call("tasks", "list"); pill.contract.subscribe("tasks", ask); ask(); pill.ready();</script>');
assert.match(SLOT_VIEW, /pill\.contract\.call/);

const WITHOUT = {
  features: saidWithout,
  signatureReads: false,
  terminalPage: false,
  historyLink: false,
  historyPage: "inbox",
  historyReads: false,
  askBesideList: true,
  search: ["Inbox"],
  behavior: ["Code mode"],
  projectFolders: false,
  leases: false,
  dataSources: false,
  slotAnswered: false,
  slotReads: false,
  coldHistoryPage: "inbox",
  phoneHistoryLink: false,
};
const SHOWN = {
  features: hubTable().filter((f) => GATED.includes(f.id) || f.stage === "Stable").map((f) => `feat:${f.id}`),
  signatureReads: true,
  terminalPage: true,
  historyLink: true,
  historyPage: "history",
  historyReads: true,
  askBesideList: false,
  search: ["Inbox", "Inbox history"],
  behavior: ["Background auto-compact", "Code mode"],
  projectFolders: true,
  leases: true,
  dataSources: true,
  slotAnswered: true,
  slotReads: true,
  coldHistoryPage: "history",
  phoneHistoryLink: true,
};
// Told nothing, a hub says neither what is unfinished (signatures, `Hidden`), which is not asked for either, nor, on
// Stable, what is only on Redpill (the Terminal): STABLE leaves out both, REDPILL signatures alone. Background
// auto-compact is on by default (`wire.rs`), so its off switch is there.
const STABLE = { ...SHOWN, features: saidAt("Stable"), signatureReads: false, terminalPage: false };
const REDPILL = { ...SHOWN, features: saidAt("Stable", "Redpill"), signatureReads: false };

for (const [name, env, want] of [
  ["a hub told to leave them out shows none of them, and is asked nothing of one", LEFT_OUT, WITHOUT],
  ["a Stable hub shows each it offers, and no part that is unfinished or only on Redpill", {}, STABLE],
  ["a Redpill hub shows each too, and no unfinished part", { PILL_HUB_REDPILL: "1" }, REDPILL],
  ["a hub told to by name shows each", { PILL_HUB_FEATURES: GATED.join(",") }, SHOWN],
]) {
  test(name, { skip: !process.env.CHROME && "CHROME is not set", timeout: 240_000 }, async (t) => {
    const app = await appOn(t, env);
    try {
      assert.deepEqual(await walk(app), want);
    } finally {
      await app.close();
    }
  });
}

test("a page left open follows its hub, with no reload: offered, Inbox History comes to its address and the switch is there; left out again, the switch goes", { skip: !process.env.CHROME && "CHROME is not set", timeout: 240_000 }, async (t) => {
  const app = await appOn(t, LEFT_OUT, { restartable: true });
  const switches = "[...document.querySelectorAll('.us-page .hx-beh .u-toggle-n')].map((n) => n.textContent.trim()).join()";
  const said = () => app.run("(__pill.the().status.features ?? []).filter((f) => f.startsWith('feat:'))");
  const to = (hash) => app.run(`(location.hash = ${J(hash)}, true)`);
  try {
    await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true", 30_000);
    await app.run("(window.__samePage = true)");
    await to("#/settings/models/claude-code");
    await app.until(`${switches} === 'Code mode'`, 20_000);
    assert.deepEqual(await said(), saidWithout);
    await to("#/inbox/history");
    await app.until("!!document.querySelector('.main.akn') && !document.querySelector('.main.ih')", 20_000);
    // Blank is as if it were not set: what a Stable hub offers with nothing told.
    await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: " " });
    await app.until("!!document.querySelector('.main.ih') && !document.querySelector('.main.akn')", 40_000);
    assert.equal(await app.run("location.hash"), "#/inbox/history", "the address was left as it is");
    assert.deepEqual(await said(), saidAt("Stable"));
    await to("#/settings/models/claude-code");
    await app.until(`${switches} === 'Background auto-compact,Code mode'`, 20_000);
    await app.restartHub("0.1.1+abc123", LEFT_OUT);
    await app.until(`${switches} === 'Code mode'`, 40_000);
    assert.deepEqual(await said(), saidWithout);
    assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");
  } finally {
    await app.close();
  }
});
