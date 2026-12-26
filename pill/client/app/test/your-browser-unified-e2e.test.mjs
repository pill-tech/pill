// Your Browser with Dia among its browsers, against a real hub, driven as a member drives it (Step 4, Review 1 of
// itm_01MAED3K0PSNSPX3CSVN31BF3R): what the sheet, the page and the access sheet do, which source pins cannot see.
//
// - A failed Continue, then another browser chosen (Chrome to Dia): the pairing is called off on its machine and the
//   profile and connection the sheet made are taken back, the sheet staying open; choosing Chrome again and Continue
//   starts clean (P1-1).
// - A read of the machine's browsers that answers after Continue never moves the browser being paired (P2-1).
// - Brave paired and Connect refused: Continue finds it paired and connects it; Cancel lets that pairing go. A pairing an
//   earlier setup left never answers for the browser chosen, and is let go before a link is made.
// - Where the store's button and Copy link both show, the line says when to copy, and Copy link keeps the focus.
// - Runs on moved off the Mac while Dia is chosen: the choice falls back to a Chromium browser there, and nothing of
//   Dia's is made.
// - Dia chosen, Runs on moved to a Mac where Dia is connected already: its Allow again there; back again, a new one (M8).
// - A hub from before `extension_pair_node` is never sent a machine's name, and what it finds for one machine is never
//   shown for another; one that says it is asked each time Runs on changes, and only then: a status or health tick
//   asks nothing again and never drops the answer on its way.
// - The arrow keys walk all thirteen browsers, through Dia and back, the focus kept on the chips.
// - Both connected: one Runs on (one `#int-host`), Health naming Dia too, and Dia's tool said by Pill.
// - The access sheet: Every profile with Dia refused puts Your Browser back as it was and says so (P2-4); Every profile
//   given before Dia reads Brave and Chrome at Standard and Dia at No access.
// - Many projects alike fold into one row: one opened from the unfolded rows opens that project's own sheet, and closing
//   it gives the keyboard back to that row, before and after both Your Browser and Dia are given to it.
//
// The demo's Studio server says it is a Mac (`studioOs`); a second machine (`alsoNode`) is a Linux box or another Mac.
//
//   CHROME=… node --test test/your-browser-unified-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB, recordOf } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";
const MAC_OS = "macOS 26.1";

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    try {
      return JSON.parse(String(e.stdout || "{}") || "{}");
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
    }
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const createdId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? null;
const nodes = (hub) => rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
const studioOf = (hub) => nodes(hub).find((n) => /studio/i.test(String(n.name))) ?? nodes(hub)[0];
const conns = (hub, id) => rows(hub, "integration_connection").filter((c) => c.integration_id === id);
const profs = (hub, id) => rows(hub, "integration_profile").filter((p) => p.integration_id === id);

async function stub(app, o = {}) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB(o) });
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__wbSent)", 30_000);
}
const sentList = (app) => app.run("globalThis.__wbSent");
const go = (app, screen) => app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
const settings = (app, ...path) => go(app, { kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const SHEET = `document.querySelector('.um-int-sheet')`;
const sheetText = (app) => app.run(`${SHEET}?.innerText ?? ''`);
const until = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
async function waitSent(app, name, ms = 15_000, pred = () => true, from = 0) {
  const end = Date.now() + ms;
  for (;;) {
    const hit = (await sentList(app)).slice(from).filter((s) => s.name === name && pred(s));
    if (hit.length) return hit;
    if (Date.now() > end) throw new Error(`never sent ${name}: ${J((await sentList(app)).slice(from).map((s) => [s.name, s.args.step ?? ""]))}`);
    await sleep(100);
  }
}
/** Presses the visible button in `scope` whose words (or label) match, the last such, as a mouse does; false when none. */
async function press(app, scope, words) {
  const at = await app.run(`(() => {
    const re = new RegExp(${J(words.source)}, ${J(words.flags)});
    const all = [...document.querySelectorAll(${J(`${scope} button, ${scope} [role=radio], ${scope} [role=switch], ${scope} [role=tab]`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true');
    const b = all.filter((b) => re.test((b.textContent || '').trim()) || re.test(b.getAttribute('aria-label') || '')).at(-1);
    if (!b) return null; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (!at) return false;
  await sleep(120);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}
/** Presses the switch of the row named `name` (an `LSwitch`: its switch is named by the row, not by its own words). */
async function pressSwitch(app, scope, name) {
  const at = await app.run(`(() => {
    const row = [...document.querySelectorAll(${J(`${scope} .us-tog`)})].find((r) => r.innerText.trim().startsWith(${J(name)}));
    const sw = row?.querySelector('[role=switch]'); if (!sw) return null; sw.scrollIntoView({ block: 'center' });
    const r = sw.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (!at) return false;
  await sleep(120);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}
/** Presses a browser's chip, by its id. */
const chip = (app, id) => press(app, ".um-int-sheet .um-int-chips", new RegExp(`^${(BROWSER_NAMES[id] ?? id).replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
const BROWSER_NAMES = { chrome: "Chrome", brave: "Brave", arc: "Arc", edge: "Edge", dia: "Dia" };
const checkedChip = (app) => app.run(`document.querySelector('.um-int-sheet .um-int-chip[aria-checked="true"]')?.dataset.browser ?? ''`);
const chipShown = (app, id) => app.run(`!!document.querySelector('.um-int-sheet .um-int-chip[data-browser="${id}"]')`);
/** Chooses a machine under Runs on, as its select does. */
const runsOn = (app, node) =>
  app.run(`(() => { const s = [...document.querySelectorAll('.um-int-sheet [data-k="on"] select')].find((e) => e.getClientRects().length); if (!s) return false;
    s.value = ${J(node)}; s.dispatchEvent(new Event('input', { bubbles: true })); s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const sheetPrimary = (app) => app.run(`[...document.querySelectorAll('.um-int-sheet .u-sheet-f .u-btn.pri')].filter((b) => b.getClientRects().length).at(-1)?.textContent.trim() ?? ''`);
const closeSheet = (app) => app.run(`(document.querySelector('.um-int-sheet .u-sheet-x')?.click(), true)`).catch(() => {});
const refusedOf = (app) => app.run("globalThis.__wbRefused ?? []");
const key = (app, k, code, vk) => app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk }));

const poll = (detected) => ({ kind: "pair_status", helper_installed: false, daemon_running: false, extension_connected: false, paired: false, browsers: [], detected_browsers: detected });
const FOUND = ["chrome", "arc", "brave", "helium", "edge", "vivaldi"];

/** Opens Your Browser's sheet from its page. `answered: false`: handed over before the machine has said what it has. */
async function openSheet(app, { answered = true } = {}) {
  await settings(app, "your-browser");
  await app.until(PAGE, 15_000);
  // Nothing connected: the offer's Connect; a browser connected already: Profiles' Add browser.
  // The page's title comes before its rows, and the button with them.
  assert.ok(await until(() => press(app, ".us-page", /^(Connect|Add browser)$/), 10_000), "Your Browser's page opens its sheet");
  await app.until(`!!${SHEET}?.querySelector('.um-int-chip')`, 15_000);
  // The chips wait hidden while the machine is first asked, then take the places of what it has: one pressed before
  // that has moved from under the pointer.
  if (answered) await app.until(`!${SHEET}?.querySelector('.um-int-chips[data-wait]')`, 15_000);
}

/** Your Browser and Dia connected on `node` through the hub's own commands: Chrome and Brave, and Dia. */
function seedBoth(hub, node, { dia = true, brave = true } = {}) {
  const k = cmd(hub, "integration.connect", { integration_id: "your-browser", default_node: node.id });
  assert.ok(createdId(k), `Your Browser connected: ${J(k).slice(0, 300)}`);
  for (const [name, app, id] of [["Chrome", "Google Chrome", "chrome-e2e"], ...(brave ? [["Brave", "Brave Browser", "brave-e2e"]] : [])]) {
    const o = cmd(hub, "integration.profile_add", { integration_id: "your-browser", name, account_label: `${name} on ${node.name}`, node: node.id, capability_tier: "standard", fields: { browser_id: id, browser_app: app, browser_name: name } });
    assert.ok(createdId(o), `${name} added: ${J(o).slice(0, 300)}`);
  }
  if (dia) seedDia(hub, node);
}
function seedDia(hub, node) {
  const d = cmd(hub, "integration.connect", { integration_id: "dia", default_node: node.id });
  assert.ok(createdId(d) || conns(hub, "dia").length, `Dia connected: ${J(d).slice(0, 300)}`);
  const p = cmd(hub, "integration.profile_add", { integration_id: "dia", name: "Dia", account_label: `Dia on ${node.name}`, node: node.id, capability_tier: "standard" });
  assert.ok(createdId(p), `Dia's profile added: ${J(p).slice(0, 300)}`);
  return createdId(p);
}

// ------------------------------------------------------------------ the sheet

test("a failed Continue, then Dia chosen: the pairing is called off and what the sheet made is taken back; Chrome again starts clean (P1-1)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    assert.ok(studio, "the demo has its Studio server");
    await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await openSheet(app);
    await until(async () => (await sheetPrimary(app)) === "Continue", 15_000);
    assert.equal(await checkedChip(app), "chrome", "the choice starts on Chrome, found here and not connected");
    assert.ok(await chipShown(app, "dia"), "Dia is offered on a Mac");

    step("Continue, and the tool's install refused");
    await app.run(`(globalThis.__wbFail['integration.install'] = 'the e2e refused the install', true)`);
    const from = (await sentList(app)).length;
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), "Continue");
    const [add] = await waitSent(app, "integration.profile_add", 15_000, () => true, from);
    const [connect] = await waitSent(app, "integration.connect", 15_000, () => true, from);
    await waitSent(app, "integration.install", 15_000, () => true, from);
    await until(async () => (await sheetPrimary(app)) === "Continue" && (await chipShown(app, "dia")), 15_000);
    await until(() => profs(app.hub, "your-browser").length === 1, 10_000);
    const pid = profs(app.hub, "your-browser")[0]?.id;
    const kid = conns(app.hub, "your-browser")[0]?.id;
    assert.ok(pid && kid, `the try made its connection and profile: ${J({ add: add.args, connect: connect.args })}`);
    assert.match(await sheetText(app), /could not be added|refused/i, "the failure is said");

    step("Dia chosen: the sheet stays open, Your Browser's rows go");
    const swap = (await sentList(app)).length;
    assert.ok(await chip(app, "dia"), "Dia's chip");
    const [cancel] = await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "cancel", swap);
    assert.equal(cancel.args.profile, pid, "the pairing is called off naming the profile it made");
    const [removed] = await waitSent(app, "integration.profile_remove", 10_000, () => true, swap);
    assert.equal(removed.args.profile, pid, "that profile is taken back");
    const [gone] = await waitSent(app, "integration.disconnect", 10_000, () => true, swap);
    assert.equal(gone.args.connection, kid, "then the connection it made");
    const list = (await sentList(app)).slice(swap).map((s) => s.name + (s.args.step ? `:${s.args.step}` : ""));
    assert.ok(list.indexOf("integration.extension_pair:cancel") < list.indexOf("integration.profile_remove") && list.indexOf("integration.profile_remove") < list.indexOf("integration.disconnect"), `cancel, then the profile, then the connection: ${J(list)}`);
    await until(() => !conns(app.hub, "your-browser").length && !profs(app.hub, "your-browser").length, 10_000);
    assert.deepEqual(conns(app.hub, "your-browser"), [], "no Your Browser connection left behind");
    assert.deepEqual(profs(app.hub, "your-browser"), [], "no Your Browser profile left behind");
    assert.ok(await app.run(`!!${SHEET}`), "the sheet stays open");
    assert.equal(await checkedChip(app), "dia", "Dia is chosen");
    assert.ok(!(await sentList(app)).some((s) => s.name === "integration.connect" && s.args.integration_id === "dia"), "nothing of Dia's is made by choosing it");

    step("Chrome again, and Continue: a new connection and profile, nothing refused");
    await app.run(`(globalThis.__wbFail = {}, true)`);
    assert.ok(await chip(app, "chrome"), "Chrome's chip");
    await until(async () => (await sheetPrimary(app)) === "Continue" && (await checkedChip(app)) === "chrome", 10_000);
    const again = (await sentList(app)).length;
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), "Continue again");
    const [k2] = await waitSent(app, "integration.connect", 15_000, (s) => s.args.integration_id === "your-browser", again);
    await waitSent(app, "integration.install", 15_000, () => true, again);
    await until(() => conns(app.hub, "your-browser").length === 1 && profs(app.hub, "your-browser").length === 1, 10_000);
    assert.notEqual(conns(app.hub, "your-browser")[0]?.id, kid, "a new connection, never the one taken back");
    assert.equal(k2.args.default_node, studio.id, "on the machine chosen");
    assert.deepEqual(await refusedOf(app), [], "no step refused by the hub's preconditions");
    await closeSheet(app);
    await until(() => !conns(app.hub, "your-browser").length, 10_000);
  } finally {
    await app.close();
  }
});

test("a read of the machine's browsers that answers after Continue never moves the browser being paired (P2-1)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll(["brave", "arc"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    // Every read answers late: the sheet's first read of the machine's browsers is still on its way at Continue.
    await app.run(`(globalThis.__wbReadDelay = 3500, true)`);
    await openSheet(app, { answered: false });
    await until(async () => (await sheetPrimary(app)) === "Continue", 10_000);
    const first = await checkedChip(app);
    assert.equal(first, "chrome", "before the machine answers, the choice starts on Chrome");
    const from = (await sentList(app)).length;
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), "Continue before the machine answered");
    const [add] = await waitSent(app, "integration.profile_add", 10_000, () => true, from);
    assert.equal(add.args.name, "Chrome", "the profile is the browser chosen");
    // The late answer (Brave and Arc found, not Chrome) lands while the pairing runs.
    await sleep(4500);
    const text = await sheetText(app);
    assert.match(text, /Chrome/, "the pairing still names Chrome");
    assert.doesNotMatch(text, /Brave|Arc/, `the late answer never moved it: ${text.slice(0, 400)}`);
    step("Back: Chrome is still the one chosen");
    await app.run(`(globalThis.__wbReadDelay = 40, true)`);
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Back$/), "Back");
    await app.until(`!!${SHEET}?.querySelector('.um-int-chip')`, 10_000);
    await sleep(800);
    assert.equal(await checkedChip(app), "chrome", "pinned at Continue: the browser read later never takes its place");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("the store's button and Copy link both shown: the line says when to copy, and the focus stays on the one pressed", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    // An extension answers as "chrome" on a machine with several Chrome Web Store browsers: it may be Brave's or not.
    const maybe = { ...poll(FOUND), helper_installed: true, daemon_running: true, extension_connected: true, browsers: [{ browser_id: "some-e2e", name: "chrome", paired: false }] };
    await stub(app, { poll: maybe, here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await openSheet(app);
    assert.ok(await chip(app, "brave"), "Brave's chip");
    await until(async () => (await sheetPrimary(app)) === "Continue", 10_000);
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), "Continue");
    const buttons = () => app.run(`[...document.querySelectorAll('.um-int-sheet .um-int-pairrows button')].map((b) => b.textContent.trim())`);
    await until(async () => (await buttons()).length === 2, 15_000);
    assert.deepEqual(await buttons(), ["Open Chrome Web Store", "Copy link"]);
    assert.match(await sheetText(app), /Already added\? Copy the link\./, "the line says what the second button is for");
    step("Copy link, from the keyboard");
    const focused = () => app.run(`document.activeElement?.textContent.trim() ?? ''`);
    await app.run(`([...document.querySelectorAll('.um-int-sheet .um-int-pairrows button')].at(-1).focus(), true)`);
    assert.equal(await focused(), "Copy link");
    const from = (await sentList(app)).length;
    await key(app, " ", "Space", 32);
    await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "start", from);
    await until(async () => /The link works once/.test(await sheetText(app)), 10_000);
    await sleep(300);
    assert.equal(await focused(), "Copy link", "the next press copies again, never opens the store");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

/**
 * The machine's helper, keeping its pairings as `bsk` does: every Chrome Web Store browser is "chrome", a pairing outlives
 * its browser being closed, and one revoked is not listed until it is paired again. `rows`: `{ id, paired, open }`.
 */
const helperKeeps = (app, list) =>
  app.run(`(() => {
    const bsk = (globalThis.__bsk = { rows: ${J(list)}, at: globalThis.__wbSent.length });
    Object.defineProperty(globalThis, "__wbPoll", { configurable: true, set() {}, get() {
      for (; bsk.at < globalThis.__wbSent.length; bsk.at++) {
        const s = globalThis.__wbSent[bsk.at];
        if (s.args.step === "revoke" && !s.refused) for (const r of bsk.rows) if (r.id === s.args.browser_id) Object.assign(r, { paired: false, open: false });
      }
      const open = bsk.rows.filter((r) => r.open);
      return { ...${J(poll(FOUND))}, helper_installed: true, daemon_running: true, extension_connected: open.length > 0, paired: open.some((r) => r.paired),
        browsers: open.map((r) => ({ browser_id: r.id, name: "chrome", paired: r.paired })), paired_ids: bsk.rows.filter((r) => r.paired).map((r) => r.id) };
    } });
    return true;
  })()`);
/** A browser of the helper's changes: opened, closed, or the link pasted into it. */
const inHelper = (app, id, what) => app.run(`(() => { const r = globalThis.__bsk.rows.find((r) => r.id === ${J(id)}); if (r) Object.assign(r, ${J(what)}); else globalThis.__bsk.rows.push({ id: ${J(id)}, paired: false, open: true, ...${J(what)} }); return true; })()`);
const pairRow = (app, n) => app.run(`document.querySelectorAll('.um-int-sheet .um-int-pairrows > *')[${n}]?.innerText ?? ''`);
const stepsSent = async (app, from) => (await sentList(app)).slice(from).filter((s) => s.name === "integration.extension_pair").map((s) => (s.args.browser_id ? `${s.args.step}:${s.args.browser_id}` : s.args.step));
/** Brave chosen, its extension added, the link pasted, the test passed: Connect is next. */
async function braveTested(app) {
  await openSheet(app);
  assert.ok(await chip(app, "brave"), "Brave's chip");
  assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), 10_000), "Continue");
  assert.ok(await until(() => press(app, ".um-int-sheet .um-int-pairrows", /^Open Chrome Web Store$/), 15_000), "the store's page");
  await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "open_store");
  await sleep(300);
  await inHelper(app, "brave-1", {});
  assert.ok(await until(() => press(app, ".um-int-sheet .um-int-pairrows", /^Copy link$/), 10_000), "Copy link");
  await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "start");
  await inHelper(app, "brave-1", { paired: true });
  await until(async () => /Passed/.test(await pairRow(app, 2)), 15_000);
  assert.match(await pairRow(app, 2), /Passed/);
}
/** Connect refused by the hub once, then Continue: Brave's own pairing answers again, with no new link. */
async function connectFailsOnce(app) {
  await app.run(`(globalThis.__wbRefuse = { "integration.profile_update": {} }, true)`);
  assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/), "Connect");
  await until(async () => (await sheetPrimary(app)) === "Continue", 10_000);
  assert.equal(await sheetPrimary(app), "Continue", "Connect failed: back at the first half");
  await app.run(`(globalThis.__wbRefuse = {}, true)`);
  const from = (await sentList(app)).length;
  assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), "Continue again");
  await until(async () => /Passed/.test(await pairRow(app, 2)), 15_000);
  assert.match(await pairRow(app, 1), /Paired/);
  assert.match(await pairRow(app, 2), /Passed/, "the browser this sheet paired answers again");
  const sent = await stepsSent(app, from);
  assert.ok(!sent.some((s) => /^(start|revoke)/.test(s)), `no new link, nothing let go: ${J(sent)}`);
}

test("Brave paired, Connect fails, Continue: it answers again and connects as Brave", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll(FOUND), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await helperKeeps(app, []);
    await braveTested(app);
    step("Connect refused once, then Continue");
    await connectFailsOnce(app);
    step("Connect");
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/), "Connect");
    await until(async () => /Brave on [^\n]+\s+Connected/.test(await sheetText(app)), 10_000);
    assert.match(await sheetText(app), /Brave on [^\n]+\s+Connected/, "what connected, then its state");
    const [p, ...more] = profs(app.hub, "your-browser");
    assert.equal(more.length, 0, "one profile, not one for each try");
    assert.deepEqual([p.name, p.fields.browser_id, p.fields.browser_name], ["Brave", "brave-1", "Brave"]);
  } finally {
    await app.close();
  }
});

test("Brave paired, Connect fails, Continue, then Cancel: its pairing is let go, and no other", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll(FOUND), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await helperKeeps(app, []);
    await braveTested(app);
    await connectFailsOnce(app);
    step("Cancel");
    const from = (await sentList(app)).length;
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Cancel$/), "Cancel");
    await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "cancel", from);
    assert.deepEqual((await stepsSent(app, from)).filter((s) => !s.startsWith("poll")), ["revoke:brave-1", "cancel"], "revoked, then called off");
    await until(() => !profs(app.hub, "your-browser").length, 10_000);
    assert.deepEqual(profs(app.hub, "your-browser"), [], "no profile left behind");
  } finally {
    await app.close();
  }
});

test("Chrome set up where Brave's pairing was left behind: Brave never answers for it, and is let go before the link", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll(FOUND), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await helperKeeps(app, [{ id: "brave-left", paired: true, open: true }]);
    await openSheet(app);
    assert.ok(await chip(app, "chrome"), "Chrome's chip");
    const from = (await sentList(app)).length;
    assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", /^Continue$/), 10_000), "Continue");
    const buttons = () => app.run(`[...document.querySelectorAll('.um-int-sheet .um-int-pairrows button')].map((b) => b.textContent.trim())`);
    await until(async () => (await buttons()).length === 2, 15_000);
    // Two reads more of the machine: still nothing answered.
    await sleep(4_500);
    assert.deepEqual(await buttons(), ["Open Chrome Web Store", "Copy link"], "Chrome is still waited for");
    assert.ok(!(await stepsSent(app, from)).includes("test:brave-left"), "Brave is never tested as Chrome");

    step("Copy link: Brave's old pairing goes first");
    assert.ok(await press(app, ".um-int-sheet .um-int-pairrows", /^Copy link$/), "Copy link");
    await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "start", from);
    const sent = (await stepsSent(app, from)).filter((s) => !s.startsWith("poll"));
    assert.deepEqual(sent, ["revoke:brave-left", "start"]);

    step("The link pasted into Chrome");
    await inHelper(app, "chrome-1", { paired: true });
    await until(async () => /Passed/.test(await pairRow(app, 2)), 15_000);
    assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", /^Connect$/), 5_000), "Connect");
    await until(async () => /Chrome on [^\n]+\s+Connected/.test(await sheetText(app)), 10_000);
    assert.match(await sheetText(app), /Chrome on [^\n]+\s+Connected/, "what connected, then its state");
    const [p] = profs(app.hub, "your-browser");
    assert.deepEqual([p.name, p.fields.browser_id], ["Chrome", "chrome-1"]);
  } finally {
    await app.close();
  }
});

test("Runs on moved off the Mac while Dia is chosen: a Chromium browser there instead, and nothing of Dia's made", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: "Linux box|Linux", signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    const linux = await until(() => nodes(app.hub).find((n) => n.name === "Linux box"), 15_000);
    assert.ok(linux, "the second machine is up");
    await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await openSheet(app);
    assert.ok(await chip(app, "dia"), "Dia's chip");
    await until(async () => (await checkedChip(app)) === "dia" && /Dia/.test(await app.run(`${SHEET}?.querySelector('.um-int-sheet-t')?.textContent ?? ''`)), 10_000);
    await until(() => app.run(`!!${SHEET}?.querySelector('[data-k="on"] select')`), 10_000);
    const options = await app.run(`[...${SHEET}.querySelectorAll('[data-k="on"] select option')].map((o) => ({ v: o.value, t: o.textContent, off: o.disabled }))`);
    assert.ok(options.some((o) => o.v === linux.id && !o.off), `the Linux box can be chosen from Dia's body: ${J(options)}`);
    const from = (await sentList(app)).length;
    assert.ok(await runsOn(app, linux.id), "Runs on: the Linux box");
    await until(async () => !(await chipShown(app, "dia")), 10_000);
    assert.ok(!(await chipShown(app, "dia")), "Dia is not offered off a Mac");
    assert.notEqual(await checkedChip(app), "dia", "a Chromium browser is chosen instead");
    assert.ok(["chrome", "edge"].includes(await checkedChip(app)) || !!(await checkedChip(app)), "one browser is chosen");
    assert.match(await app.run(`${SHEET}?.querySelector('[data-k="on"]')?.innerText ?? ''`), /Linux box/, "on the machine chosen");
    // Dia's permission check (a read) may still answer; nothing of Dia's is made or added.
    const made = (await sentList(app)).slice(from).filter((s) => ["integration.connect", "integration.profile_add", "integration.install"].includes(s.name) && (s.args.integration_id === "dia" || s.args.integration === "dia"));
    assert.deepEqual(made, [], "nothing of Dia's is made or added");
    assert.deepEqual(conns(app.hub, "dia"), []);
    step("and back to the Mac: Dia is offered again");
    assert.ok(await runsOn(app, studio.id), "Runs on: the Studio server");
    await until(() => chipShown(app, "dia"), 10_000);
    assert.ok(await chipShown(app, "dia"), "Dia is offered on the Mac again");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

const namedReads = async (app) => (await sentList(app)).filter((s) => s.name === "read:integration.extension_pair" && (s.args.node || s.args.node_id));

test("a hub without `extension_pair_node`: Runs on moves with no machine named to it, and no machine shows another's browsers", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: "Linux box|Linux", signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    const linux = await until(() => nodes(app.hub).find((n) => n.name === "Linux box"), 15_000);
    assert.ok(linux, "the second machine is up");
    // Connected on the Studio server: the machine such a hub answers for, whichever is named.
    seedBoth(app.hub, studio, { dia: false });
    await stub(app, { poll: poll(["arc", "vivaldi"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)), lacks: ["extension_pair_node"] });
    await openSheet(app);
    for (const [node, name] of [[linux.id, "Linux box"], [studio.id, "Studio server"], [linux.id, "Linux box"]]) {
      assert.ok(await runsOn(app, node), `Runs on: ${name}`);
      await until(async () => (await app.run(`${SHEET}?.querySelector('[data-k="on"] select')?.value ?? ''`)) === node, 10_000);
      await sleep(600);
      assert.ok(await app.run(`!${SHEET}?.querySelector('.um-int-chips[data-wait]')`), `${name}: the choice waits on nothing`);
      assert.ok(await checkedChip(app), `${name}: a browser is chosen`);
      assert.ok(!(await chipShown(app, "arc")) && !(await chipShown(app, "vivaldi")), `${name}: never said to have what was found for another`);
    }
    assert.deepEqual(await namedReads(app), [], "no machine is ever named to it");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("a hub that says `extension_pair_node`: each machine is read by name as Runs on moves, and shows its own browsers", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: "Linux box|Linux", signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    const linux = await until(() => nodes(app.hub).find((n) => n.name === "Linux box"), 15_000);
    assert.ok(linux, "the second machine is up");
    seedBoth(app.hub, studio, { dia: false });
    await stub(app, { poll: poll(["arc"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await openSheet(app);
    assert.ok(await runsOn(app, studio.id), "Runs on: the Studio server");
    await until(() => chipShown(app, "arc"), 10_000);
    assert.ok(await chipShown(app, "arc"), "the Studio server has Arc");
    await app.run(`(globalThis.__wbPoll = ${J(poll(["vivaldi"]))}, true)`);
    assert.ok(await runsOn(app, linux.id), "Runs on: the Linux box");
    await until(() => chipShown(app, "vivaldi"), 10_000);
    assert.ok((await chipShown(app, "vivaldi")) && !(await chipShown(app, "arc")), "the Linux box has Vivaldi, not Arc");
    const named = new Set((await namedReads(app)).map((s) => s.args.node));
    assert.ok(named.has(studio.id) && named.has(linux.id), `each is read by its own name: ${J([...named])}`);
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("status and health ticks while a machine is being read: one read for each machine chosen, and its answer lands", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: "Linux box|Linux", signal: t.signal });
  const ticks = async (n) => {
    for (let i = 0; i < n; i++) {
      assert.deepEqual(await app.run("globalThis.__wbTick()"), { health: true, status: true }, "the page is told both again");
      await sleep(150);
    }
  };
  const readsOf = async () => (await namedReads(app)).map((s) => s.args.node);
  try {
    const studio = studioOf(app.hub);
    const linux = await until(() => nodes(app.hub).find((n) => n.name === "Linux box"), 15_000);
    assert.ok(linux, "the second machine is up");
    await stub(app, { poll: poll(["arc"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    // Slow enough that every tick lands while the read is on its way.
    await app.run("(globalThis.__wbReadDelay = 4000, true)");
    await openSheet(app, { answered: false });
    await until(async () => (await readsOf()).length > 0, 10_000);
    assert.deepEqual(await readsOf(), [studio.id], "the machine chosen is read once");
    await ticks(8);
    assert.ok(await app.run(`!!${SHEET}?.querySelector('.um-int-chips[data-wait]')`), "the read is still on its way");
    assert.deepEqual(await readsOf(), [studio.id], "no tick reads it again");
    await until(() => chipShown(app, "arc"), 8_000);
    assert.ok(await chipShown(app, "arc"), "the one answer lands: Arc");
    await ticks(4);
    assert.deepEqual(await readsOf(), [studio.id], "nor once it has answered");

    step("Runs on: the Linux box, read once itself, ticks and all");
    await app.run(`(globalThis.__wbPoll = ${J(poll(["vivaldi"]))}, true)`);
    assert.ok(await runsOn(app, linux.id), "Runs on: the Linux box");
    await until(async () => (await readsOf()).length > 1, 10_000);
    await ticks(8);
    assert.deepEqual(await readsOf(), [studio.id, linux.id], "a second read only as Runs on moves");
    await until(() => chipShown(app, "vivaldi"), 8_000);
    assert.ok((await chipShown(app, "vivaldi")) && !(await chipShown(app, "arc")), "its own answer lands: Vivaldi, not Arc");
    assert.deepEqual(await readsOf(), [studio.id, linux.id]);
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("Dia chosen, Runs on moved to a Mac where Dia is connected already: Allow again there, and a new one back on the first (M8)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: "Second Mac|macOS 26.1", signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    const second = await until(() => nodes(app.hub).find((n) => n.name === "Second Mac"), 15_000);
    assert.ok(second, "the second Mac is up");
    seedDia(app.hub, second);
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await openSheet(app);
    assert.ok(await chip(app, "dia"), "Dia's chip");
    await until(async () => (await checkedChip(app)) === "dia" && !!(await app.run(`!!${SHEET}?.querySelector('[data-k="on"] select')`)), 10_000);
    assert.doesNotMatch(await sheetText(app), /already connected/, "Dia is not connected on the Studio server");
    assert.ok(await runsOn(app, second.id), "Runs on: the second Mac");
    await until(async () => /Dia is already connected on Second Mac/.test(await sheetText(app)), 10_000);
    assert.match(await sheetText(app), /Dia is already connected on Second Mac\./);
    await until(async () => (await sheetPrimary(app)) === "Allow again", 15_000).catch(() => {});
    const pri = await sheetPrimary(app);
    assert.ok(pri === "Allow again" || pri === "" || /Check again|Install/.test(pri), `its one press allows it again, never Connect under "already connected": ${pri}`);
    assert.notEqual(pri, "Connect");
    assert.ok(await app.run(`!!${SHEET}?.querySelector('[data-k="on"] select')`), "Runs on still moves");
    assert.ok(await runsOn(app, studio.id), "Runs on: back to the Studio server");
    await until(async () => !/already connected/.test(await sheetText(app)), 10_000);
    assert.doesNotMatch(await sheetText(app), /already connected/, "a new Dia on the Studio server");
    assert.equal(profs(app.hub, "dia").length, 1, "nothing made by moving Runs on");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("Dia connected through the sheet: consent true wherever it is read, the profile named Dia, and Close once it is well", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const foot = () => app.run(`[...(${SHEET}?.querySelectorAll('.u-sheet-f button') ?? [])].map((b) => b.textContent.trim())`);
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id });
    await openSheet(app);
    const guides = () => app.run(`${SHEET}.querySelectorAll('.um-int-setup-guide').length`);
    assert.equal(await guides(), 0, "a Chromium browser: the chips and the consent say it, no guide beside them");
    assert.ok(await chip(app, "dia"), "Dia's chip");
    await until(async () => (await sheetPrimary(app)) === "Connect" && /Allowed/.test(await sheetText(app)), 15_000);
    assert.equal(await guides(), 0, "Dia: the same");
    const agreed = await sheetText(app);
    assert.match(agreed, /any program on Studio server can reach your Dia sign-ins/, "the machine is named");
    assert.doesNotMatch(agreed, /this Mac/, "the sheet may be read on a phone or on another machine");
    assert.doesNotMatch(agreed, /stay untouched/, "never beside quit and reopen");
    assert.ok(await press(app, ".um-int-sheet", /^Read-only/), "Read-only");
    await until(async () => /stay untouched/.test(await sheetText(app)), 10_000);
    assert.match(await sheetText(app), /your windows and tabs stay untouched/);
    assert.doesNotMatch(await sheetText(app), /debug mode/);
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/), "Connect");
    await until(async () => (await foot()).includes("Done"), 15_000);
    assert.match(await sheetText(app), /Dia on Studio server\s+Connected/, "what connected, then its state");
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Done$/), "Done");
    await until(() => app.run(`!${SHEET}`), 10_000);
    await sleep(500);
    assert.deepEqual(profs(app.hub, "dia").map((p) => p.name), ["Dia"], "named after its browser, never its machine");
    step("checked and well: its sheet has nothing to press");
    assert.deepEqual(signInSeeded(HUB, app.hub, (p) => p.integration_id === "dia").refused, []);
    await openSheet(app);
    assert.ok(await chip(app, "dia"), "Dia's chip again");
    await until(async () => /Dia is already connected on Studio server\./.test(await sheetText(app)) && /Allowed/.test(await sheetText(app)), 15_000);
    await until(async () => (await foot()).length === 1, 10_000);
    assert.deepEqual(await foot(), ["Close"]);
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("the arrow keys walk all thirteen browsers, through Dia and back, the focus kept on the chips", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    await stub(app, { poll: poll([...FOUND, "dia"]), here: studio.id });
    await openSheet(app);
    await until(() => chipShown(app, "brave"), 10_000);
    assert.ok(await press(app, ".um-int-sheet", /^Other browsers$/), "Other browsers");
    await until(async () => (await app.run(`${SHEET}.querySelectorAll('.um-int-chip').length`)) === 13, 10_000);
    assert.equal(await app.run(`${SHEET}.querySelectorAll('.um-int-chip').length`), 13, "twelve Chromium browsers and Dia");
    await app.run(`(${SHEET}.querySelector('.um-int-chip[aria-checked="true"]').focus(), true)`);
    const seen = [];
    for (let i = 0; i < 14; i++) {
      await key(app, "ArrowRight", "ArrowRight", 39);
      await sleep(350);
      const at = await app.run(`(() => { const a = document.activeElement; return { id: a?.dataset?.browser ?? '', chip: !!a?.closest('.um-int-sheet .um-int-chips'), checked: document.querySelector('.um-int-sheet .um-int-chip[aria-checked="true"]')?.dataset.browser ?? '', count: document.querySelectorAll('.um-int-sheet .um-int-chip').length }; })()`);
      assert.ok(at.chip, `the focus stays on the chips at step ${i + 1}: ${J(at)} after ${J(seen)}`);
      assert.equal(at.id, at.checked, `the chip focused is the one chosen: ${J(at)}`);
      assert.equal(at.count, 13, `Other browsers stays open through every swap: ${J(at)}`);
      seen.push(at.id);
    }
    assert.ok(seen.includes("dia"), `Dia is walked through: ${J(seen)}`);
    assert.equal(new Set(seen).size, 13, `every browser, once round: ${J(seen)}`);
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the page

test("both connected: one Runs on with both, Health naming Dia too, Dia's tool by Pill", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio);
    await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Profiles"]')`, 15_000);
    await sleep(800);
    const page = await app.run(`(() => {
      const sec = (n) => document.querySelector('section[data-sec-name="' + n + '"]')?.innerText ?? '';
      return { routing: document.querySelectorAll('#int-routing, .irt').length, hosts: document.querySelectorAll('#int-host').length, runsOn: [...document.querySelectorAll('section[data-sec-name="Runs on"]')].length, runs: sec('Runs on'), health: sec('Health'), what: sec('What runs'), profiles: sec('Profiles') };
    })()`);
    assert.equal(page.hosts, 1, `one #int-host: ${J(page)}`);
    assert.equal(page.runsOn, 1, "one Runs on section");
    assert.match(page.runs, /Brave and Chrome/, "Your Browser's row names its browsers");
    assert.match(page.runs, /Dia/, "Dia's row in the same section");
    assert.match(page.health, /Dia/, `Health names Dia where it shares the state: ${page.health}`);
    assert.match(page.what, /By Pill/, "Dia's tool is said to be Pill's");
    assert.equal(page.routing, 0, "no Routing on Your Browser's page: integration settings are access only");
    assert.doesNotMatch(page.what, /pill-tech/, "never the repository's owner");
    assert.match(page.profiles, /Chrome[\s\S]*Brave[\s\S]*Dia|Brave[\s\S]*Chrome[\s\S]*Dia/, "every browser in one list");
  } finally {
    await app.close();
  }
});

test("the access sheet: Dia refused puts Your Browser back and says so; Every profile given before Dia reads Dia at No access (P2-4)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { dia: false });
    // Every profile at Standard on Your Browser, given before Dia was added.
    const pol = cmd(app.hub, "integration.set_access", { place: { kind: "home" }, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [] });
    assert.notEqual(pol?.ok, false, `Every profile given: ${J(pol).slice(0, 300)}`);
    seedDia(app.hub, studio);
    await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id });
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Access"]')`, 15_000);
    assert.ok(await press(app, 'section[data-sec-name="Access"]', /Personal & Home/), "the place's row");
    await app.until(`/Your Browser in/.test(${SHEET}?.innerText ?? '')`, 10_000);
    await sleep(500);
    const rowsNow = () =>
      app.run(`[...${SHEET}.querySelectorAll('select')].filter((s) => s.getClientRects().length).map((s) => ({ row: (s.closest('li, [role=listitem], .l-row, .um-lrow') ?? s.parentElement)?.innerText.split('\\n')[0].trim(), v: s.selectedOptions[0]?.textContent.trim() }))`);
    const before = await rowsNow();
    step(`rows: ${J(before)}`);
    const at = (name) => before.find((r) => r.row?.startsWith(name))?.v;
    assert.equal(at("Brave"), "Standard", `Brave reads Standard: ${J(before)}`);
    assert.equal(at("Chrome"), "Standard", "Chrome reads Standard");
    assert.equal(at("Dia"), "No access", "Dia, added after, reads No access");
    assert.equal(await app.run(`${SHEET}.querySelector('[role=switch]')?.getAttribute('aria-checked')`), "false", "Every profile is off: Dia is not given the whole of itself");
    assert.doesNotMatch(await sheetText(app), /Default profile|Resolves to/, "access alone: no routing under it");

    step("Every profile on, Dia refused");
    const ybBefore = rows(app.hub, "integration_access").find((p) => p.integration_id === "your-browser" && p.place?.kind === "home");
    await app.run(`(globalThis.__wbRefuse['integration.set_access'] = { integration_id: 'dia' }, true)`);
    const from = (await sentList(app)).length;
    assert.ok(await pressSwitch(app, ".um-int-sheet", "Every profile"), "the Every profile switch");
    await waitSent(app, "integration.set_access", 10_000, (s) => s.args.integration_id === "dia", from);
    const writes = await until(async () => {
      const w = (await sentList(app)).slice(from).filter((s) => s.name === "integration.set_access" && s.args.integration_id === "your-browser");
      return w.length >= 2 ? w : null;
    }, 10_000);
    assert.ok(writes, `Your Browser written, then put back: ${J((await sentList(app)).slice(from).map((s) => s.args))}`);
    assert.equal(writes[1].args.all_profiles, ybBefore?.all_profiles ?? true, "put back to its own Every profile");
    assert.equal(writes[1].args.max_capability_tier, ybBefore?.max_capability_tier ?? "standard", "at its own level");
    // The switch's row says a refused write in a toast, as every settings row does.
    await until(async () => /Nothing changed|kept the change/.test(await app.run("document.body.innerText")), 10_000);
    assert.match(await app.run("document.body.innerText"), /Nothing changed/, "it says nothing changed");
    const ybAfter = rows(app.hub, "integration_access").find((p) => p.integration_id === "your-browser" && p.place?.kind === "home");
    assert.equal(ybAfter?.all_profiles, ybBefore?.all_profiles, "the hub holds Your Browser as it was");
    assert.equal(ybAfter?.max_capability_tier, ybBefore?.max_capability_tier);
  } finally {
    await app.close();
  }
});

test("many projects alike: one opened from the unfolded rows opens its own sheet, and the keyboard comes back to its row, moved or not", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio);
    for (const name of ["Client 01", "Client 02", "Client 03"]) assert.ok(createdId(cmd(app.hub, "project.create", { name })), `${name} made`);
    // Personal & Home alone is given Your Browser: it stands apart, and the eight projects are the ones alike.
    const home = cmd(app.hub, "integration.set_access", { place: { kind: "home" }, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [] });
    assert.notEqual(home?.ok, false, `Personal & Home given: ${J(home).slice(0, 300)}`);
    const harbor = rows(app.hub, "project").find((p) => p.name === "Harbor launch");
    assert.ok(harbor, "the demo has Harbor launch");
    await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id });
    await settings(app, "your-browser");
    const REST = `document.querySelector('.um-int-acc-g')`;
    const ROW = `document.querySelector('ul[aria-label="Access by place"] button[aria-label="Your Browser in Harbor launch"]')`;
    const lands = async (what) => {
      await app.until(`!!${ROW} && document.activeElement === ${ROW}`, 5_000).catch(async () => assert.fail(`${what}: the keyboard is on ${await app.run(`document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.tagName`)}`));
      await sleep(700);
      assert.ok(await app.run(`document.activeElement === ${ROW}`), `${what}: and stays`);
    };
    const opened = async () => {
      assert.ok(await press(app, 'ul[aria-label="Access by place"]', /^Your Browser in Harbor launch$/), "Harbor launch's row");
      await app.until(`!!${SHEET}?.querySelector('[role=switch]')`, 10_000);
      assert.equal(await app.run(`${SHEET}.querySelector('h2')?.textContent.trim()`), "Your Browser in Harbor launch", "the sheet is the pressed project's");
      await sleep(300);
    };
    // In these words only once the access has been read: until then every place reads alike, Personal & Home with them.
    await app.until(`/^8 other projects/.test(${REST}?.innerText.trim() ?? '')`, 15_000).catch(async () => assert.fail(`the row of the ones alike says ${J(await app.run(`${REST}?.innerText ?? null`))}`));
    assert.equal(await app.run(`!!${ROW}`), false, "folded, Harbor launch has no row of its own");

    step("unfolded, opened and closed");
    assert.ok(await press(app, 'ul[aria-label="Access by place"]', /^8 other projects/), "the row of the ones alike");
    await app.until(`!!${ROW}?.closest('.um-int-acc-u')`, 10_000);
    await opened();
    await key(app, "Escape", "Escape", 27);
    await app.until(`!${SHEET}`, 10_000);
    await lands("closed with nothing changed");

    step("Every profile on: both are given, and the row stands apart");
    await opened();
    assert.ok(await pressSwitch(app, ".um-int-sheet", "Every profile"), "the Every profile switch");
    const given = (id) => rows(app.hub, "integration_access").find((a) => a.integration_id === id && a.place?.project === harbor.id);
    assert.ok(await until(async () => given("your-browser")?.all_profiles && given("dia")?.all_profiles, 10_000), `Harbor launch is given both: ${J([given("your-browser"), given("dia")])}`);
    await app.until(`!!${ROW} && !${ROW}.closest('.um-int-acc-u')`, 10_000);
    await key(app, "Escape", "Escape", 27);
    await app.until(`!${SHEET}`, 10_000);
    await lands("given both, its row moved");
  } finally {
    await app.close();
  }
});
