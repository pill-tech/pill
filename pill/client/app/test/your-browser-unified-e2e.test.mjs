// Your Browser with Dia among its browsers, against a real hub, driven as a member drives it (Step 4, Review 1 of
// itm_01MAED3K0PSNSPX3CSVN31BF3R): what the sheet, the page and the access sheet do, which source pins cannot see.
//
// - A failed Continue, then another browser chosen (Chrome to Dia): the pairing is called off on its machine and the
//   profile and connection the sheet made are taken back, the sheet staying open; choosing Chrome again and Continue
//   starts clean (P1-1).
// - A read of the machine's browsers that answers after Continue never moves the browser being paired (P2-1).
// - Brave paired and Connect refused: Continue finds it paired and connects it; Cancel lets that pairing go. A pairing an
//   earlier setup left never answers for the browser chosen, and is let go before a link is made.
// - A double press on Continue, or on Dia's Connect, leaves the sheet open and what it began going, though the sheet has
//   shrunk from under its second half; the same press later closes it.
// - Where the store's button and Copy link both show, the line says when to copy, and Copy link keeps the focus.
// - Runs on moved off the Mac while Dia is chosen: the choice falls back to a Chromium browser there, and nothing of
//   Dia's is made.
// - Dia chosen, Runs on moved to a Mac where Dia is connected already: its Allow again there; back again, a new one (M8).
// - A hub from before `extension_pair_node` is never sent a machine's name, and what it finds for one machine is never
//   shown for another; one that says it is asked each time Runs on changes, and only then: a status or health tick
//   asks nothing again and never drops the answer on its way.
// - The arrow keys walk all thirteen browsers, through Dia and back, the focus kept on the chips.
// - Both connected: one Runs on (one `#int-host`), Health naming Dia too, and Dia's tool said by Pill.
// - Disconnect cancelled while it runs and refused then: a toast says how things stand, what was left behind and why, and
//   the dialog says it once more when opened. Refused with projects using it: the full gap over the fault, every frame.
// - The page left while Disconnect runs: refused, the toast says what was left behind and outlives the next press; done,
//   nobody is taken back to Integrations. The same for another integration's Disconnect and a profile's Remove.
// - A tool's row: Not installed, and Not found only once an install went through. A Mac renamed since Dia was allowed, or
//   iMessage, or a browser paired on it.
// - Disconnect refused for Dia after Chrome's went through says both, and the same press then finishes it; cancelled and
//   opened again before it answers, the toast at its end still says whose sign-in the first press left behind.
// - Disconnect with nothing paired and no Dia names Your Browser and its machine, no extension, evenly spaced.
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
import { pressTwice } from "./integrations-setup-wait-lib.mjs";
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
/** Waits until `el` has stood in one place for 400 ms: a press goes to where it was, and a page still coming in moves it. */
async function still(app, el) {
  let was = "";
  let since = Date.now();
  assert.ok(
    await until(async () => {
      const at = await app.run(`(() => { const e = ${el}; if (!e) return ''; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round).join(); })()`);
      if (!at || at !== was) [was, since] = [at, Date.now()];
      return !!at && Date.now() - since >= 400;
    }, 15_000),
    `${el} stands still`,
  );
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

/** What the sheet says and what was asked of the hub, for a wait that came to nothing: a setup that failed says why here. */
const sheetNow = async (app) => `the sheet says ${J(await sheetText(app))}, sent ${J((await sentList(app)).slice(-8).map((s) => [s.name, s.args.step ?? "", ...(s.refused ? ["refused"] : [])]))}`;
/** Presses `words` in `scope` once it is there and stands still: a sheet still growing moves it from under the press. */
async function pressStill(app, scope, words, what) {
  const el = `[...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true' && new RegExp(${J(words.source)}, ${J(words.flags)}).test((b.textContent || '').trim())).at(-1)`;
  assert.ok(await until(() => app.run(`!!(${el})`), 15_000), `${what}: never offered; ${await sheetNow(app)}`);
  await still(app, el).catch(async (e) => assert.fail(`${what}: ${e.message}; ${await sheetNow(app)}`));
  assert.ok(await press(app, scope, words), `${what}: gone as it was pressed; ${await sheetNow(app)}`);
}
/** Presses Continue, the sheet's own way on, once it is offered and stands still. */
async function pressContinue(app, what = "Continue") {
  assert.ok(await until(async () => (await sheetPrimary(app)) === "Continue", 10_000), `${what}: not offered, but "${await sheetPrimary(app)}"; ${await sheetNow(app)}`);
  await pressStill(app, ".um-int-sheet .u-sheet-f", /^Continue$/, what);
}
const pairButtons = (app) => app.run(`[...document.querySelectorAll('.um-int-sheet .um-int-pairrows button')].map((b) => b.textContent.trim())`);
/** Waits for the pairing step's two buttons: a setup that failed instead is told by what the sheet says. */
async function pairingShown(app) {
  assert.ok(await until(async () => (await pairButtons(app)).length === 2, 15_000), `the pairing step never came: buttons ${J(await pairButtons(app))}; ${await sheetNow(app)}`);
}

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
    await pressContinue(app);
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
    await pressContinue(app, "Continue again");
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
    await app.run(`(globalThis.__wbReadDelay = 6000, true)`);
    await openSheet(app, { answered: false });
    await until(async () => (await sheetPrimary(app)) === "Continue", 10_000);
    const first = await checkedChip(app);
    assert.equal(first, "chrome", "before the machine answers, the choice starts on Chrome");
    const from = (await sentList(app)).length;
    await pressContinue(app, "Continue before the machine answered");
    const [add] = await waitSent(app, "integration.profile_add", 10_000, () => true, from);
    assert.equal(add.args.name, "Chrome", "the profile is the browser chosen");
    // The late answer (Brave and Arc found, not Chrome) lands while the pairing runs.
    await sleep(7000);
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

test("a double press on Continue, or on Dia's Connect: its second half, outside the sheet by then, closes nothing", { skip: why || false }, async (t) => {
  // The gap is measured in the page: a busy machine can stretch the 150ms past the 500 that make two presses one, and two
  // presses that far apart are no double press. Such a try says nothing either way, and is made again.
  const once = async (width, height, id, label) => {
    const at = `${id}, ${width}x${height}`;
    const app = await openApp({ width, height, plugins: true, studioOs: MAC_OS, signal: t.signal });
    try {
      const studio = studioOf(app.hub);
      await stub(app, { poll: poll(["chrome", "brave", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
      await openSheet(app);
      if (width === 390) {
        await until(async () => /Open Pill on .+ to connect its Chrome\./.test(await sheetText(app)), 15_000);
        const foot = await app.run(`[...${SHEET}.querySelectorAll('.u-sheet-f .u-btn')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim())`);
        assert.deepEqual(foot, ["Close"], `${at}: Chrome's, before Dia is chosen`);
      }
      if (id === "dia") {
        // A phone's sheet rises from the foot of the screen: its chips move until it is up.
        await still(app, `${SHEET}?.querySelector('.um-int-chip[data-browser="dia"]')`);
        assert.ok(await chip(app, "dia"), "Dia's chip");
        assert.ok(await until(async () => (await checkedChip(app)) === "dia", 5_000), `${at}: Dia is chosen, not ${await checkedChip(app)}`);
      }
      assert.ok(await until(async () => (await sheetPrimary(app)) === label, 15_000), `${at}: the sheet offers "${label}", not "${await sheetPrimary(app)}"`);
      const PRIMARY = `[...${SHEET}.querySelectorAll('.u-sheet-f .u-btn.pri')].at(-1)`;
      await still(app, PRIMARY);
      const spot = await app.run(`(() => { const r = ${PRIMARY}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.run(`(globalThis.__wbHold = { "integration.install": 5000, "integration.profile_test": 5000 }, globalThis.__presses = [], ["pointerdown", "click"].forEach((type) => addEventListener(type, () => __presses.push({ type, at: performance.now() }), true)), true)`);
      const from = (await sentList(app)).length;
      const on = await pressTwice(app, new RegExp(`^${label}$`));
      // Counted as they go down: a sheet closed by the second takes what was pressed with it, and no click follows.
      const presses = await app.run("__presses");
      assert.equal(presses.filter((p) => p.type === "pointerdown").length, 2, `${at}: two presses`);
      const gap = Math.round(presses.at(-1).at - presses.find((p) => p.type === "click").at);
      t.diagnostic(`${at}: the second half on "${on}", ${gap}ms after the first`);
      if (gap >= 500) return false;
      await waitSent(app, id === "dia" ? "integration.install" : "integration.connect", 10_000, () => true, from);
      await sleep(600);
      assert.ok(await app.run(`!!${SHEET}`), `${at}: still open, the second half on "${on}" ${gap}ms after the first`);
      const undone = (await sentList(app)).slice(from).filter((s) => s.args.step === "cancel" || /^integration\.(disconnect|profile_remove)$/.test(s.name));
      assert.deepEqual(undone, [], `${at}: nothing called off or taken back`);
      // A phone's sheet stands on the screen's foot: it shrinks from its top, its foot staying under the finger.
      if (width === 390) return true;
      assert.equal(on, "outside", `${at}: the sheet has shrunk from under it`);
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...spot, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
      assert.ok(await until(() => app.run(`!${SHEET}`), 5_000), `${at}: the same press later, by itself, closes it`);
      return true;
    } finally {
      await app.close();
    }
  };
  for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]])
    for (const [id, label] of [["chrome", "Continue"], ["dia", "Connect"]]) {
      // A phone is never the machine Chrome is paired on: its sheet says where to go, and has nothing to press twice.
      if (width === 390 && id === "chrome") continue;
      let judged = false;
      for (let n = 0; n < 6 && !judged; n++) judged = await once(width, height, id, label);
      assert.ok(judged, `${id}, ${width}x${height}: this machine never pressed twice within 500ms`);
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
    await pressContinue(app);
    await pairingShown(app);
    assert.deepEqual(await pairButtons(app), ["Open Chrome Web Store", "Copy link"]);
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
/** Waits for a pairing step to be sent: a press that missed is told by what the sheet says. */
const sentOrSheet = (app, step) => waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === step).catch(async (e) => assert.fail(`${e.message}; ${await sheetNow(app)}`));
/** Brave chosen, its extension added, the link pasted, the test passed: Connect is next. */
async function braveTested(app) {
  await openSheet(app);
  assert.ok(await chip(app, "brave"), "Brave's chip");
  await pressContinue(app);
  await pressStill(app, ".um-int-sheet .um-int-pairrows", /^Open Chrome Web Store$/, "the store's page");
  await sentOrSheet(app, "open_store");
  await sleep(300);
  await inHelper(app, "brave-1", {});
  await pressStill(app, ".um-int-sheet .um-int-pairrows", /^Copy link$/, "Copy link");
  await sentOrSheet(app, "start");
  await inHelper(app, "brave-1", { paired: true });
  await until(async () => /Passed/.test(await pairRow(app, 2)), 15_000);
  assert.match(await pairRow(app, 2), /Passed/);
}
/** Connect refused by the hub once, then Continue: Brave's own pairing answers again, with no new link. */
async function connectFailsOnce(app) {
  await app.run(`(globalThis.__wbRefuse = { "integration.profile_update": {} }, true)`);
  assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/), "Connect");
  assert.ok(await until(async () => (await sheetPrimary(app)) === "Continue", 10_000), `Connect failed: back at the first half, not "${await sheetPrimary(app)}"; ${await sheetNow(app)}`);
  await app.run(`(globalThis.__wbRefuse = {}, true)`);
  const from = (await sentList(app)).length;
  await pressContinue(app, "Continue again");
  assert.ok(await until(async () => /Passed/.test(await pairRow(app, 2)), 15_000), `never answered again; ${await sheetNow(app)}`);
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
    // Within 500ms of Continue it is the other half of a double press, and does nothing: a member's comes later.
    await sleep(600);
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
    await pressContinue(app);
    await pairingShown(app);
    // Two reads more of the machine: still nothing answered.
    await sleep(4_500);
    assert.deepEqual(await pairButtons(app), ["Open Chrome Web Store", "Copy link"], `Chrome is still waited for; ${await sheetNow(app)}`);
    assert.ok(!(await stepsSent(app, from)).includes("test:brave-left"), "Brave is never tested as Chrome");

    step("Copy link: Brave's old pairing goes first");
    await pressStill(app, ".um-int-sheet .um-int-pairrows", /^Copy link$/, "Copy link");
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
    await until(async () => (await sheetPrimary(app)) === "Allow again", 15_000);
    assert.equal(await sheetPrimary(app), "Allow again", `its one press allows it again, never Connect under "already connected"`);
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
    step("its tool gone from the machine since: the sheet installs it, however well Dia was last seen");
    await app.run(`(globalThis.__wbFail["integration.owner_step"] = "pill-dia-mcp is not installed on this machine", true)`);
    await openSheet(app);
    assert.ok(await chip(app, "dia"), "Dia's chip, its tool gone");
    await until(async () => (await sheetPrimary(app)) === "Install & check", 15_000);
    assert.deepEqual(await foot(), ["Cancel", "Check again", "Install & check"]);
    assert.match(await sheetText(app), /Tool for Dia\s+On Studio server\s+Not installed/, "the tool is what is missing, never Dia");
    assert.doesNotMatch(await sheetText(app), /already connected|to check its permissions/, "nothing over or under the rows says otherwise, or again");
    await app.run(`(globalThis.__wbHold = { ...globalThis.__wbHold, "integration.install": 1500 }, true)`);
    await app.run(`(delete globalThis.__wbFail["integration.owner_step"], true)`);
    assert.ok(await press(app, ".um-int-sheet .u-sheet-f", /^Install & check$/), "Install & check");
    // Said at once, and only until the install proves slow (650ms): looked for as it comes, never read twice.
    await app.until(`/Installing the tool for Dia on Studio server\\./.test(${SHEET}?.innerText ?? '')`, 5_000);
    // While it installs the foot is Cancel alone.
    await until(async () => (await foot()).join() === "Close", 15_000);
    assert.deepEqual(await foot(), ["Close"], "installed and allowed: nothing left to press");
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

test("Disconnect refused for Dia after Chrome's went through: who is gone and who is not, then the rest by the same press", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const dialog = () => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
  const pressIn = (words) => press(app, "[role=dialog], [role=alertdialog]", words);
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { brave: false });
    const dia = conns(app.hub, "dia")[0];
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(dia.id)} }, true)`);
    // Chrome's machine cannot be asked to forget its sign-in: it is left behind, which the end has to say.
    await app.run(`(globalThis.__wbFail["integration.profile_secret_clear"] = "Studio server is not connected", true)`);
    const LEFT = "Chrome's sign-in is still on Studio server, which is not connected.";
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Profiles"]')`, 15_000);
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 10_000), "Disconnect Your Browser");
    await until(async () => /This disconnects/.test(await dialog()), 10_000);
    assert.match(await dialog(), /This disconnects Chrome and Dia on Studio server, and stops any work agents have open there\./);
    assert.ok(await pressIn(/^Disconnect$/), "Disconnect");
    await until(async () => /still connected/.test(await dialog()), 15_000);
    const stands = /Chrome is disconnected\. Dia is still connected\./;
    assert.match(await dialog(), stands, "both said, never the refusal alone");
    assert.ok((await dialog()).includes(LEFT), `and what Chrome left: ${await dialog()}`);
    await app.run(`(delete globalThis.__wbFail["integration.profile_secret_clear"], true)`);
    assert.doesNotMatch(await dialog(), /Disconnect again|This disconnects|Nothing uses it now|Dia is disconnected/, "how it stands, why, and the button: nothing else");
    const gap = await app.run(`(() => { const d = [...document.querySelectorAll('.u-confirm')].at(-1); return Math.round(d.querySelector('.u-note.fault').getBoundingClientRect().top - d.querySelector('.u-sheet-d').getBoundingClientRect().bottom); })()`);
    assert.equal(gap, 12, "the kit's own gap between how it stands and why");
    assert.deepEqual([conns(app.hub, "your-browser").length, conns(app.hub, "dia").length], [0, 1]);
    step("refused again: it still says how things stand, and what finishes it");
    const from = (await sentList(app)).length;
    assert.ok(await until(() => pressIn(/^Disconnect Dia$/), 5_000), "Disconnect Dia");
    await waitSent(app, "integration.disconnect", 10_000, () => true, from);
    await sleep(500);
    assert.match(await dialog(), stands);
    assert.ok(await until(async () => /Disconnect Dia/.test(await dialog()), 5_000), "the same press stands");
    step("pressed again once the hub takes it: Dia goes too");
    await app.run(`(globalThis.__wbRefuse = {}, globalThis.__wbHold = { "integration.disconnect": true }, true)`);
    const last = (await sentList(app)).length;
    assert.ok(await until(() => pressIn(/^Disconnect Dia$/), 5_000), "Disconnect Dia, again");
    await waitSent(app, "integration.disconnect", 10_000, () => true, last);
    step("cancelled and opened again before it answers: the same disconnect, still saying how things stand");
    assert.ok(await until(() => pressIn(/^Cancel$/), 5_000), "Cancel");
    assert.ok(await until(async () => !(await dialog()), 10_000), "the dialog is gone");
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 10_000), "Disconnect Your Browser, again");
    assert.ok(await until(async () => stands.test(await dialog()), 10_000), `it says how things stand: ${await dialog()}`);
    assert.ok((await dialog()).includes(LEFT));
    step("it answers: the last word still has what the first press left behind");
    await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
    const toasts = () => app.run(`document.querySelector('.u-toasts')?.innerText ?? ''`);
    assert.ok(await until(async () => (await toasts()).includes("Your Browser disconnected"), 15_000), `the toast: ${await toasts()}`);
    assert.ok((await toasts()).replace(/\s+/g, " ").includes(`Your Browser disconnected ${LEFT}`), `with Chrome's sign-in: ${await toasts()}`);
    await until(() => !conns(app.hub, "dia").length, 15_000);
    assert.equal(conns(app.hub, "dia").length, 0);
  } finally {
    await app.close();
  }
});

test("Disconnect with nothing paired and no Dia: Your Browser on its own machine, evenly spaced, refused or not", { skip: why || false }, async (t) => {
  for (const [width, height, frame] of [[1440, 900, "desktop"], [834, 1194, "tablet"], [390, 844, "phone"]]) {
    const app = await openApp({ width, height, plugins: true, studioOs: MAC_OS, signal: t.signal });
    const dialog = () => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
    /** The empty room between two things: what is seen, whatever makes it (a margin, or a padding of the line's own). */
    const gaps = () => app.run(`(() => {
      const d = [...document.querySelectorAll('.u-confirm')].at(-1);
      const box = (sel) => { const el = d.querySelector(sel); if (!el) return null; const r = el.getBoundingClientRect(), s = getComputedStyle(el); return { top: r.top + parseFloat(s.paddingTop), bottom: r.bottom - parseFloat(s.paddingBottom) }; };
      const [lead, none, fault] = ['.u-sheet-d', '.us-none', '.u-note.fault'].map(box);
      return { over: Math.round(none.top - lead.bottom), under: fault ? Math.round(fault.top - none.bottom) : null };
    })()`);
    try {
      const studio = studioOf(app.hub);
      const k = cmd(app.hub, "integration.connect", { integration_id: "your-browser", default_node: studio.id });
      assert.ok(createdId(k), `Your Browser connected: ${J(k).slice(0, 300)}`);
      await stub(app, { poll: poll(["chrome"]), here: studio.id, record: recordOf((kind) => rows(app.hub, kind)) });
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(createdId(k))} }, true)`);
      await settings(app, "your-browser");
      // Its last sections come after its first: pressed before the page stands, the press lands where the button was.
      await app.until(`!!document.querySelector('section[data-sec-name="What runs"]')`, 15_000);
      assert.match(await app.run(`document.querySelector('section[data-sec-name="Profiles"]').innerText`), /None paired yet/, `${frame}: Profiles is never a heading alone`);
      assert.equal(await app.run(`!!document.querySelector('section[data-sec-name="Profiles"] ul')`), false, `${frame}: nor an empty list`);
      const ways = await app.run(`[...document.querySelectorAll('section[data-sec-name="Health"] button, section[data-sec-name="Profiles"] button')].filter((b) => b.getClientRects().length).map((b) => b.getAttribute('aria-label') || b.textContent.trim())`);
      assert.deepEqual(ways, ["Pair browser"], `${frame}: one way to pair the first`);
      await sleep(900);
      assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 15_000), `${frame}: Disconnect Your Browser`);
      assert.ok(await until(async () => /This disconnects/.test(await dialog()), 10_000), `${frame}: the dialog opens`);
      assert.match(await dialog(), /This disconnects Your Browser on Studio server, and stops any work agents have open there\./);
      assert.doesNotMatch(await dialog(), /other browsers|this machine|The extension stays/i, "no other browsers, no extension: there is none");
      assert.match(await dialog(), /Nothing uses it now\./);
      await sleep(700);
      const before = await gaps();
      assert.equal(before.over, 12, `${frame}: over "Nothing uses it now."`);
      assert.ok(await until(() => press(app, "[role=dialog], [role=alertdialog]", /^Disconnect$/), 5_000), "Disconnect");
      assert.ok(await until(async () => /The hub refused it/.test(await dialog()), 10_000), `refused: ${await dialog()}`);
      const after = await gaps();
      assert.equal(after.over, before.over, `${frame}: nothing over it moves`);
      assert.equal(after.under, 12, `${frame}: over the fault`);
    } finally {
      await app.close();
    }
  }
});

test("Disconnect cancelled while it runs, then refused for Dia: a toast says so, and the dialog says it once more when opened", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const dialog = () => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
  const pressIn = (words) => press(app, "[role=dialog], [role=alertdialog]", words);
  // The cards alone: the line kept for a screen reader stays in the page after its toast has gone.
  const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((c) => c.innerText).join('\\n')`);
  const open = async () => {
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 10_000), "Disconnect Your Browser");
    assert.ok(await until(dialog, 10_000), "the dialog opens");
  };
  const LEFT = "Chrome's sign-in is still on Studio server, which is not connected.";
  const STANDS = `Chrome is disconnected. Dia is still connected. ${LEFT}`;
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { brave: false });
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(app.hub, "dia")[0].id)} }, true)`);
    await app.run(`(globalThis.__wbFail["integration.profile_secret_clear"] = "Studio server is not connected", globalThis.__wbHold = { "integration.disconnect": true }, true)`);
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="What runs"]')`, 15_000);
    await sleep(900);
    await open();
    assert.ok(await until(() => pressIn(/^Disconnect$/), 5_000), "Disconnect");
    await waitSent(app, "integration.disconnect", 10_000);
    step("cancelled with Chrome's on its way; then Chrome goes and Dia is refused");
    assert.ok(await until(() => pressIn(/^Cancel$/), 5_000), "Cancel");
    assert.ok(await until(async () => !(await dialog()), 10_000), "the dialog is gone");
    await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
    assert.ok(await until(async () => (await toasts()).replace(/\s+/g, " ").includes(`${STANDS} The hub refused it (e2e).`), 15_000), `how things stand, what was left and why: ${await toasts()}`);
    for (const width of [1440, 390]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
      await sleep(200);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) :is(.u-toast-t, .u-toast-s)')].map((x) => x.scrollHeight <= x.clientHeight + 1)`), [true, true], `${width}: said whole, never cut short`);
    }
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.equal(await dialog(), "", "nothing opens by itself");
    await until(() => !conns(app.hub, "your-browser").length, 10_000);
    assert.deepEqual([conns(app.hub, "your-browser").length, conns(app.hub, "dia").length], [0, 1]);
    step("opened again: the same, and the press that finishes it; the toast gives way");
    await open();
    const says = await dialog();
    assert.ok(says.includes(STANDS), says);
    assert.match(says, /The hub refused it/);
    assert.match(says, /Disconnect Dia/);
    assert.doesNotMatch(says, /This disconnects/);
    assert.ok(await until(async () => !(await toasts()).includes("still connected"), 5_000), `never said twice: ${await toasts()}`);
    step("finished: the last word still has what the first press left behind");
    await app.run(`(delete globalThis.__wbFail["integration.profile_secret_clear"], globalThis.__wbRefuse = {}, true)`);
    assert.ok(await until(() => pressIn(/^Disconnect Dia$/), 5_000), "Disconnect Dia");
    assert.ok(await until(async () => (await toasts()).replace(/\s+/g, " ").includes(`Your Browser disconnected ${LEFT}`), 15_000), `the toast: ${await toasts()}`);
    assert.ok(await until(() => !conns(app.hub, "dia").length, 15_000), "Dia is gone too");
  } finally {
    await app.close();
  }
});

test("Disconnect refused with nothing gone yet and the dialog closed: said once on opening again, then a fresh start", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const dialog = () => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
  const pressIn = (words) => press(app, "[role=dialog], [role=alertdialog]", words);
  // The cards alone: the line kept for a screen reader stays in the page after its toast has gone.
  const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((c) => c.innerText).join('\\n')`);
  const open = async () => {
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 10_000), "Disconnect Your Browser");
    assert.ok(await until(async () => /This disconnects/.test(await dialog()), 10_000), "the dialog opens");
  };
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { brave: false, dia: false });
    await stub(app, { poll: poll(["chrome"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    // Held, then failed: refused only once the dialog has been closed.
    await app.run(`(globalThis.__wbFail["integration.disconnect"] = "The hub refused it (e2e).", globalThis.__wbHold = { "integration.disconnect": true }, true)`);
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="What runs"]')`, 15_000);
    await sleep(900);
    await open();
    assert.ok(await until(() => pressIn(/^Disconnect$/), 5_000), "Disconnect");
    await waitSent(app, "integration.disconnect", 10_000);
    assert.ok(await until(() => pressIn(/^Cancel$/), 5_000), "Cancel");
    assert.ok(await until(async () => !(await dialog()), 10_000), "the dialog is gone");
    await app.run(`globalThis.__wbRelease()`);
    assert.ok(await until(async () => /Your Browser did not disconnect\.\s+The hub refused it/.test(await toasts()), 15_000), `the toast: ${await toasts()}`);
    await open();
    assert.match(await dialog(), /The hub refused it/, "why, on opening again");
    assert.ok(await until(() => pressIn(/^Cancel$/), 5_000), "Cancel");
    assert.ok(await until(async () => !(await dialog()), 10_000), "the dialog is gone again");
    await open();
    assert.doesNotMatch(await dialog(), /The hub refused it/, "seen once: the next press starts afresh");
    assert.equal(conns(app.hub, "your-browser").length, 1);
  } finally {
    await app.close();
  }
});

test("Disconnect refused while projects use it: the full gap between what stops and why, on every frame", { skip: why || false }, async (t) => {
  for (const [width, height, frame] of [[1440, 900, "desktop"], [834, 1194, "tablet"], [390, 844, "phone"]]) {
    const app = await openApp({ width, height, plugins: true, studioOs: MAC_OS, signal: t.signal });
    const dialog = () => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
    try {
      const studio = studioOf(app.hub);
      seedBoth(app.hub, studio, { brave: false, dia: false });
      const project = rows(app.hub, "project").find((p) => !p.archived);
      const given = cmd(app.hub, "integration.set_access", { place: { kind: "project", project: project.id }, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [] });
      assert.notEqual(given?.ok, false, `given: ${J(given).slice(0, 300)}`);
      await stub(app, { poll: poll(["chrome"]), here: studio.id, record: recordOf((kind) => rows(app.hub, kind)) });
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(app.hub, "your-browser")[0].id)} }, true)`);
      await settings(app, "your-browser");
      await app.until(`!!document.querySelector('section[data-sec-name="What runs"]')`, 15_000);
      await sleep(900);
      assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 15_000), `${frame}: Disconnect Your Browser`);
      assert.ok(await until(async () => (await dialog()).includes(project.name), 10_000), `${frame}: the project is listed: ${await dialog()}`);
      await sleep(700);
      assert.ok(await until(() => press(app, "[role=dialog], [role=alertdialog]", /^Disconnect$/), 5_000), "Disconnect");
      assert.ok(await until(async () => /The hub refused it/.test(await dialog()), 10_000), `refused: ${await dialog()}`);
      const gap = await app.run(`(() => { const d = [...document.querySelectorAll('.u-confirm')].at(-1); return Math.round(d.querySelector('.u-note.fault').getBoundingClientRect().top - d.querySelector('.us-stops').getBoundingClientRect().bottom); })()`);
      assert.equal(gap, 12, `${frame}: between the list and the fault`);
    } finally {
      await app.close();
    }
  }
});

test("a tool not there reads Not installed, and still so where its install fails; Not found only once an install went through", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const tool = () => app.run(`[...(${SHEET}?.querySelectorAll('.us-row') ?? [])].find((r) => /^Tool for iMessage/.test(r.innerText.trim()))?.querySelector('.us-row-v')?.textContent ?? null`);
  const again = async (words, says) => {
    assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", words), 10_000), String(words));
    assert.ok(await until(async () => says.test(await sheetText(app)), 15_000), `${says}: ${await sheetText(app)}`);
  };
  try {
    const studio = studioOf(app.hub);
    await stub(app, { here: studio.id });
    await app.run(`(globalThis.__wbFail["integration.owner_step"] = "imsg is not installed on this machine", globalThis.__wbFail["integration.install"] = "The download did not finish.", true)`);
    await settings(app, "imessage");
    await app.until(PAGE, 15_000);
    await app.run(`(__pill.integrations.openSetup({ integration: "imessage" }), true)`);
    assert.ok(await until(async () => (await tool()) === "Not installed", 15_000), `before: ${await sheetText(app)}`);
    await again(/^Install & check$/, /The download did not finish/);
    assert.equal(await tool(), "Not installed", "the install itself failed");
    await app.run(`(delete globalThis.__wbFail["integration.install"], true)`);
    await again(/^Install & check$/, /The tool for iMessage was installed, but still could not be found on Studio server\./);
    assert.equal(await tool(), "Not found", "installed, and not there");
    await sleep(600); // past the other half of a double press
    const from = (await sentList(app)).length;
    assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", /^Check again$/), 10_000), "Check again");
    await waitSent(app, "integration.owner_step", 10_000, () => true, from);
    await sleep(500);
    assert.equal(await tool(), "Not found", "still, as the line over it says");
    const permissions = () => app.run(`[...(${SHEET}?.querySelectorAll('.us-row') ?? [])].filter((r) => /^(Full Disk Access|Automation)/.test(r.innerText.trim())).map((r) => r.querySelector('.us-row-v')?.textContent ?? '')`);
    assert.deepEqual([...new Set(await permissions())], ["Unchecked"], "nothing to install first");
    await app.run(`(globalThis.__wbFail["integration.install"] = "The download did not finish.", globalThis.__wbHold = { "integration.install": 1500 }, true)`);
    assert.ok(await until(() => press(app, ".um-int-sheet .u-sheet-f", /^Install & check$/), 10_000), "Install & check, again");
    assert.ok(await until(async () => /Installing the tool for iMessage/.test(await sheetText(app)), 1_200), "it installs");
    assert.equal(await tool(), "Not found", "while it does, never Not installed under a line that says it was");
    assert.ok(await until(async () => /The download did not finish/.test(await sheetText(app)), 15_000), await sheetText(app));
    assert.equal(await tool(), "Not installed", "tried again, and this install failed");
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("a Mac renamed after Dia was allowed on it: Dia's page says the new name alone, and a label the member chose stays", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const signIn = () => app.run(`document.querySelector('section[data-sec-name="Permission"]')?.innerText ?? ''`);
  try {
    const studio = studioOf(app.hub);
    const id = seedDia(app.hub, studio);
    const renamed = cmd(app.hub, "node.rename", { node: studio.id, name: "Editing Mac" });
    assert.notEqual(renamed?.ok, false, `renamed: ${J(renamed).slice(0, 300)}`);
    assert.equal(profs(app.hub, "dia")[0].account_label, "Dia on Studio server", "the record keeps the old name in the label");
    await stub(app, { here: studio.id });
    await settings(app, "dia", "dia");
    assert.ok(await until(async () => /Machine\s+Editing Mac/.test(await signIn()), 15_000), `the Machine row: ${await signIn()}`);
    assert.doesNotMatch(await signIn(), /Account|Studio server/);
    cmd(app.hub, "integration.profile_update", { profile: id, account_label: "Client work" });
    assert.ok(await until(async () => /Account\s+Client work/.test(await signIn()), 15_000), `a chosen label: ${await signIn()}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ an answer that comes once the member has moved on

const dialogOf = (app) => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
/** The toasts' cards: the line kept for a screen reader stays in the page after its toast has gone. */
const toastsOf = async (app) => (await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((c) => c.innerText).join('\\n')`)).replace(/\s+/g, " ");
const titleOf = (app) => app.run(`document.querySelector('.us-page #us-t')?.textContent.trim() ?? ''`);
/** An integration's or a profile's page, once its last button is there and stands still. */
async function pageOf(app, title, button, ...path) {
  await settings(app, ...path);
  assert.ok(await until(async () => (await titleOf(app)) === title, 15_000), `${title}'s page: ${await titleOf(app)}`);
  await still(app, `[...document.querySelectorAll('.us-page button')].find((b) => b.textContent.trim() === ${J(button)})`);
}
/** Its last button pressed, then the confirm's own once it stands: the call it makes is held, on its way. */
async function pressHeld(app, button, ok, call) {
  await openConfirm(app, button);
  const from = (await sentList(app)).length;
  await app.run(`(globalThis.__wbHold = { ${J(call)}: true }, true)`);
  assert.ok(await until(() => press(app, "[role=dialog], [role=alertdialog]", ok), 5_000), String(ok));
  await waitSent(app, call, 10_000, () => true, from);
}
async function openConfirm(app, button) {
  assert.ok(await until(() => press(app, ".us-page", new RegExp(`^${button}$`)), 10_000), button);
  assert.ok(await until(() => dialogOf(app), 10_000), `${button}: the dialog opens`);
  await still(app, `[...document.querySelectorAll('.u-confirm')].at(-1)`);
}
const cancel = async (app) => {
  assert.ok(await until(() => press(app, "[role=dialog], [role=alertdialog]", /^Cancel$/), 5_000), "Cancel");
  assert.ok(await until(async () => !(await dialogOf(app)), 10_000), "the dialog is gone");
};
const release = (app) => app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
/** iMessage connected on each of `on`, its profile named after the machine, as its sheet makes it. */
function seedIMessage(hub, ...on) {
  assert.ok(createdId(cmd(hub, "integration.connect", { integration_id: "imessage", default_node: on[0].id })), "iMessage connected");
  return on.map((n, i) => {
    const o = cmd(hub, "integration.profile_add", { integration_id: "imessage", name: n.name, slug: `mac-${i + 1}`, account_label: `iMessage on ${n.name}`, node: n.id, capability_tier: "read_only" });
    assert.ok(createdId(o), `iMessage's profile: ${J(o).slice(0, 300)}`);
    return createdId(o);
  });
}

test("the page left while Disconnect runs, then refused for Dia: the toast says what Chrome left, and a press back on the page keeps it", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const STANDS = "Chrome is disconnected. Dia is still connected. Chrome's sign-in is still on Studio server, which is not connected. The hub refused it (e2e).";
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { brave: false });
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(app.hub, "dia")[0].id)} }, globalThis.__wbFail["integration.profile_secret_clear"] = "Studio server is not connected", true)`);
    await pageOf(app, "Your Browser", "Disconnect Your Browser", "your-browser");
    await pressHeld(app, "Disconnect Your Browser", /^Disconnect$/, "integration.disconnect");
    step("left for Integrations with the dialog open");
    await settings(app);
    assert.ok(await until(async () => (await titleOf(app)) === "Integrations" && !(await dialogOf(app)), 10_000), "the list, and no dialog");
    await release(app);
    assert.ok(await until(async () => (await toastsOf(app)).includes(STANDS), 10_000), `the toast: ${await toastsOf(app)}`);
    const at = Date.now();
    assert.equal(await titleOf(app), "Integrations", "and nothing moves");
    step("back within its 10 seconds, and Disconnect pressed again");
    await settings(app, "your-browser");
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 5_000), "Disconnect Your Browser");
    assert.ok(await until(async () => /This disconnects Dia on Studio server/.test(await dialogOf(app)), 5_000), `a new press, over Dia alone: ${await dialogOf(app)}`);
    await sleep(600);
    assert.ok(Date.now() - at < 9_500, "inside the toast's own time, or this proves nothing");
    assert.ok((await toastsOf(app)).includes(STANDS), `nothing else says what Chrome left: ${await toastsOf(app)}`);
  } finally {
    await app.close();
  }
});

test("Disconnect done: Integrations where the member stayed, and nowhere where they had left", { skip: why || false }, async (t) => {
  for (const leaves of [false, true]) {
    const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
    try {
      const studio = studioOf(app.hub);
      seedBoth(app.hub, studio, { brave: false });
      seedIMessage(app.hub, studio);
      await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
      for (const [id, title] of [["your-browser", "Your Browser"], ["imessage", "iMessage"]]) {
        await pageOf(app, title, `Disconnect ${title}`, id);
        await pressHeld(app, `Disconnect ${title}`, /^Disconnect$/, "integration.disconnect");
        if (leaves) {
          await settings(app, "github");
          assert.ok(await until(async () => (await titleOf(app)) === "GitHub", 10_000), "GitHub's page");
        }
        await release(app);
        assert.ok(await until(() => !conns(app.hub, id).length, 15_000), `${title} is gone`);
        assert.ok(await until(async () => (await toastsOf(app)).includes(`${title} disconnected`), 5_000), `the toast: ${await toastsOf(app)}`);
        if (!leaves) assert.ok(await until(async () => (await titleOf(app)) === "Integrations", 5_000), `${title}: on to the list, though its rows went first: ${await titleOf(app)}`);
        else {
          await sleep(800);
          assert.equal(await titleOf(app), "GitHub", `${title}: never taken back`);
        }
      }
    } finally {
      await app.close();
    }
  }
});

test("another integration's Disconnect and a profile's Remove, refused once closed: a toast, then why once on opening again", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, alsoNode: `Second Mac|${MAC_OS}`, signal: t.signal });
  const WHY = "The hub refused it (e2e).";
  try {
    const studio = studioOf(app.hub);
    const second = await until(() => nodes(app.hub).find((n) => n.name === "Second Mac"), 15_000);
    assert.ok(second, "the second Mac");
    seedIMessage(app.hub, studio, second);
    await stub(app, { here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    for (const [title, button, ok, call, text, ...path] of [
      ["iMessage", "Disconnect iMessage", /^Disconnect$/, "integration.disconnect", "iMessage did not disconnect.", "imessage"],
      ["Second Mac", "Remove profile", /^Remove$/, "integration.profile_remove", "The Second Mac profile was not removed.", "imessage", "mac-2"],
    ]) {
      step(title);
      await app.run(`(globalThis.__wbFail[${J(call)}] = ${J(WHY)}, true)`);
      await pageOf(app, title, button, ...path);
      await pressHeld(app, button, ok, call);
      await cancel(app);
      await release(app);
      assert.ok(await until(async () => (await toastsOf(app)).includes(`${text} ${WHY}`), 10_000), `the toast: ${await toastsOf(app)}`);
      assert.equal(await dialogOf(app), "", "nothing opens by itself");
      await openConfirm(app, button);
      assert.ok((await dialogOf(app)).includes(WHY), `why, on opening again: ${await dialogOf(app)}`);
      assert.ok(await until(async () => !(await toastsOf(app)).includes(text), 5_000), "never said twice");
      await cancel(app);
      await openConfirm(app, button);
      assert.ok(!(await dialogOf(app)).includes(WHY), "seen once: the next press starts afresh");
      await cancel(app);
      assert.equal(await titleOf(app), title, "still on its page");
      step(`${title}: the page left with the dialog open`);
      await pressHeld(app, button, ok, call);
      await settings(app);
      assert.ok(await until(async () => (await titleOf(app)) === "Integrations", 10_000), "the list");
      await release(app);
      assert.ok(await until(async () => (await toastsOf(app)).includes(`${text} ${WHY}`), 10_000), `the toast: ${await toastsOf(app)}`);
      await app.run(`(globalThis.__wbFail = {}, true)`);
    }
    assert.deepEqual([conns(app.hub, "imessage").length, profs(app.hub, "imessage").length], [1, 2], "all still there");
    // Back within the toast's own time, and done now: it says what no longer holds, and goes.
    const doneNow = async (title, button, ok, text, says, ...path) => {
      const at = Date.now();
      await pageOf(app, title, button, ...path);
      await openConfirm(app, button);
      assert.ok((await toastsOf(app)).includes(text), `still said: ${await toastsOf(app)}`);
      assert.ok(await until(() => press(app, "[role=dialog], [role=alertdialog]", ok), 5_000), String(ok));
      assert.ok(await until(async () => (await toastsOf(app)).includes(says), 5_000), `${says}: ${await toastsOf(app)}`);
      assert.ok(await until(async () => !(await toastsOf(app)).includes(text), 1_000), `the old one gone: ${await toastsOf(app)}`);
      assert.ok(Date.now() - at < 9_000, "inside the old toast's own time, or this proves nothing");
    };
    step("Second Mac: removed after all");
    await doneNow("Second Mac", "Remove profile", /^Remove$/, "The Second Mac profile was not removed.", "Second Mac profile removed", "imessage", "mac-2");
    step("iMessage: disconnected after all");
    await app.run(`(globalThis.__wbFail["integration.disconnect"] = ${J(WHY)}, true)`);
    await pageOf(app, "iMessage", "Disconnect iMessage", "imessage");
    await pressHeld(app, "Disconnect iMessage", /^Disconnect$/, "integration.disconnect");
    await settings(app);
    assert.ok(await until(async () => (await titleOf(app)) === "Integrations", 10_000), "the list");
    await release(app);
    assert.ok(await until(async () => (await toastsOf(app)).includes("iMessage did not disconnect."), 10_000), `the toast: ${await toastsOf(app)}`);
    await app.run(`(globalThis.__wbFail = {}, true)`);
    await doneNow("iMessage", "Disconnect iMessage", /^Disconnect$/, "iMessage did not disconnect.", "iMessage disconnected", "imessage");
  } finally {
    await app.close();
  }
});

test("a Mac renamed after iMessage and Chrome were set up on it: every page and Access say its new name; the member's and a vendor's words stay", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  const page = () => app.run(`document.querySelector('.us-page')?.innerText ?? ''`);
  const access = async () => {
    assert.ok(await until(() => press(app, '.us-page section[data-sec-name="Access"]', /Personal & Home/), 10_000), "Personal & Home");
    await app.until(`!!${SHEET}`, 10_000);
    await still(app, SHEET);
    if (await app.run(`${SHEET}.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`)) await pressSwitch(app, ".um-int-sheet", "Every profile");
    await app.until(`!!${SHEET}?.querySelector('select, [aria-haspopup]')`, 10_000).catch(() => {});
    const says = await sheetText(app);
    await closeSheet(app);
    await app.until(`!${SHEET}`, 10_000);
    return says;
  };
  try {
    const studio = studioOf(app.hub);
    const [im] = seedIMessage(app.hub, studio);
    seedBoth(app.hub, studio, { dia: false, brave: false });
    cmd(app.hub, "integration.connect", { integration_id: "github", default_node: studio.id });
    assert.ok(createdId(cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Northfield", account_label: "GitHub on Northfield", capability_tier: "standard" })), "GitHub's profile");
    signInSeeded(HUB, app.hub);
    assert.notEqual(cmd(app.hub, "node.rename", { node: studio.id, name: "Editing Mac" })?.ok, false, "renamed");
    assert.deepEqual([profs(app.hub, "imessage")[0].name, profs(app.hub, "imessage")[0].account_label], ["Studio server", "iMessage on Studio server"], "the record keeps the old name");
    await stub(app, { poll: poll(["chrome"]), here: studio.id });
    await settings(app, "imessage");
    assert.ok(await until(async () => /Profiles[^]*Editing Mac/i.test(await page()), 15_000), await page());
    assert.doesNotMatch(await page(), /Studio server/);
    const listed = () => app.run(`document.querySelector('.us-page section[data-sec-name="Profiles"] .us-row')?.innerText ?? ''`);
    assert.equal((await listed()).match(/Editing Mac/g)?.length, 1, `named after its machine, which is said once: ${await listed()}`);
    let says = await access();
    assert.match(says, /Editing Mac\s+iMessage on Editing Mac/, "iMessage's Access");
    assert.doesNotMatch(says, /Studio server/);
    await settings(app, "imessage", "mac-1");
    assert.ok(await until(async () => (await titleOf(app)) === "Editing Mac" && /Disconnect iMessage/.test(await page()), 15_000), `its own page: ${await titleOf(app)}`);
    assert.doesNotMatch(await page(), /Studio server/);
    step("a label and a name the member gave");
    cmd(app.hub, "integration.profile_update", { profile: im, account_label: "Client work", name: "Work" });
    assert.ok(await until(async () => (await titleOf(app)) === "Work" && /Account\s+Client work/.test(await page()), 15_000), await page());
    await settings(app, "imessage");
    assert.ok(await until(async () => /^Work\s+Editing Mac/.test(await listed()), 15_000), `the machine under a name the member gave: ${await listed()}`);
    step("Chrome, alone in Your Browser");
    await settings(app, "your-browser");
    assert.ok(await until(async () => (await titleOf(app)) === "Your Browser" && /Chrome\s+Editing Mac/.test(await page()), 15_000), await page());
    says = await access();
    assert.match(says, /Chrome\s+Chrome on Editing Mac/, "Your Browser's Access");
    assert.doesNotMatch(says, /Studio server/);
    step("GitHub's account is its own");
    await settings(app, "github");
    assert.ok(await until(async () => /GitHub on Northfield/.test(await page()), 15_000), await page());
    assert.match(await access(), /Northfield\s+GitHub on Northfield/);
  } finally {
    await app.close();
  }
});

/**
 * Before the stand-in: the profiles' lists and rows reach the page `ms` after everything else, as on a slow start. In the
 * order the worker sent them: it sends what a catch-up brought before it says it is caught up (`engine.ts`), so what it
 * said before then is kept until it is, the newest of each subscription alone. An empty list read before the catch-up is
 * never said after it.
 */
const LATE_PROFILES = (ms) => `(() => {
  const Real = globalThis.Worker;
  const subs = new Set();
  const note = (x) => /integration_profile/.test(JSON.stringify(x?.what ?? null)) && subs.add(x.sub);
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      const early = new Map();
      let caughtUp = false;
      const later = (read) => setTimeout(() => {
        const { values, rev } = read();
        if (values.length) this.dispatchEvent(new MessageEvent("message", { data: { op: "values", values, rev } }));
      }, ${ms});
      let rev = 0;
      this.addEventListener("message", (ev) => {
        const d = ev.data;
        if (!ev.isTrusted) return;
        if (d?.op === "status" && d.status?.caughtUp && !caughtUp) {
          caughtUp = true;
          later(() => ({ values: [...early.values()], rev }));
        }
        if (d?.op !== "values" || !Array.isArray(d.values)) return;
        const late = d.values.filter((v) => subs.has(v.sub));
        if (!late.length) return;
        d.values = d.values.filter((v) => !subs.has(v.sub));
        globalThis.__lateHeld = (globalThis.__lateHeld ?? 0) + late.length;
        if (caughtUp) return void later(() => ({ values: late, rev: d.rev }));
        rev = d.rev;
        for (const v of late) early.set(v.sub, v);
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "sub") note(m);
      if (m?.op === "subs") for (const x of m.subs ?? []) note(x);
      return super.postMessage(m, ...rest);
    }
  };
  // Every word Health and Profiles say, at every change of the page.
  const said = (globalThis.__pageSaid = []);
  new MutationObserver(() => {
    const s = ["Health", "Profiles"].map((n) => document.querySelector('section[data-sec-name="' + n + '"]')?.innerText ?? "").join(" ").replace(/\\s+/g, " ").trim();
    if (s && said.at(-1) !== s) said.push(s);
  }).observe(document, { childList: true, subtree: true, characterData: true });
})()`;

test("reloaded at Your Browser while its profiles are still on their way: nothing says none is paired, or offers to pair a first", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { dia: false, brave: false });
    signInSeeded(HUB, app.hub);
    await settings(app, "your-browser");
    await app.until(PAGE, 15_000);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LATE_PROFILES(1200) });
    await stub(app, { poll: poll(["chrome"]), here: studio.id });
    assert.ok(await until(async () => /Chrome/.test(await app.run(`document.querySelector('section[data-sec-name="Profiles"]')?.innerText ?? ''`)), 20_000), "Chrome comes");
    const said = await app.run("globalThis.__pageSaid");
    assert.ok((await app.run("globalThis.__lateHeld")) > 0 && said.some((s) => /Profiles/i.test(s) && !/Chrome/.test(s)), `the page was drawn before they came: ${J(said)}`);
    for (const s of said) assert.doesNotMatch(s, /None paired yet|Not paired|Pair browser|that is gone|Not yet/, s);
  } finally {
    await app.close();
  }
});

test("places alike at two levels fold into one row with both under its name, and nothing empty before its arrow", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 390, height: 844, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    seedBoth(app.hub, studio, { brave: false });
    for (const name of ["Client 01", "Client 02", "Client 03"]) assert.ok(createdId(cmd(app.hub, "project.create", { name })), `${name} made`);
    for (const p of rows(app.hub, "project").filter((x) => !x.archived))
      for (const [integration_id, max_capability_tier] of [["your-browser", "standard"], ["dia", "read_only"]]) {
        const a = cmd(app.hub, "integration.set_access", { place: { kind: "project", project: p.id }, integration_id, all_profiles: true, max_capability_tier, profiles: [] });
        assert.notEqual(a?.ok, false, `${p.name} given ${integration_id}: ${J(a).slice(0, 300)}`);
      }
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id });
    await settings(app, "your-browser");
    const REST = `document.querySelector('.um-int-acc-g')`;
    const LEVELS = "Chrome, standard; Dia, read-only";
    await app.until(`!!${REST}?.innerText.includes(${J(LEVELS)})`, 15_000).catch(async () => assert.fail(`the folded row says ${J(await app.run(`${REST}?.innerText ?? null`))}`));
    assert.deepEqual(await app.run(`[...${REST}.querySelector('.us-row-e').children].map((e) => e.tagName.toLowerCase())`), ["svg"], "the arrow alone at its end");
    await still(app, REST);
    assert.ok(await press(app, 'ul[aria-label="Access by place"]', /other projects|\d+ projects/), "unfolds");
    await app.until(`!!document.querySelector('.um-int-acc-u button')`, 10_000).catch(async () => assert.fail(`not unfolded: ${J(await app.run(`${REST}?.getAttribute('aria-expanded') ?? null`))}`));
    assert.match(await app.run(`document.querySelector('.um-int-acc-u button').getAttribute('aria-label')`), /^Your Browser in .+: Chrome, standard; Dia, read-only$/, "both levels in its name");
  } finally {
    await app.close();
  }
});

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

/** The hub's `integration.catalog` answer saying `node` can hold a call from elsewhere in its sandbox: the demo's cannot. */
const SANDBOXED = (node) => `(() => {
  const asked = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", ({ data: d }) => {
        if (d?.op !== "reply" || !asked.delete(d.req) || !d.value || typeof d.value !== "object") return;
        const caps = d.value.node_capabilities ?? {};
        d.value.node_capabilities = { ...caps, [${J(node)}]: { ...caps[${J(node)}], sandboxes_integrations: true, sandboxes_offline_integrations: true, online: true } };
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "get" && m.ask?.what === "read" && m.ask.name === "integration.catalog") asked.add(m.req);
      return super.postMessage(m, ...rest);
    }
  };
})();`;

test("no browser paired yet beside Dia: Other browsers in Runs on, its prompt and the access sheet, never an unnamed switch", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    const k = cmd(app.hub, "integration.connect", { integration_id: "your-browser", default_node: studio.id });
    assert.ok(createdId(k), `Your Browser connected: ${J(k).slice(0, 300)}`);
    const off = cmd(app.hub, "integration.update", { connection: createdId(k), proxy_allowed: false });
    assert.notEqual(off?.ok, false, `other machines off: ${J(off).slice(0, 300)}`);
    seedDia(app.hub, studio);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SANDBOXED(studio.id) });
    await stub(app, { poll: poll(["chrome", "dia"]), here: studio.id, record: recordOf((kind) => rows(app.hub, kind)) });
    await settings(app, "your-browser");
    const HOST = 'section[data-sec-name="Runs on"]';
    await app.until(`document.querySelectorAll(${J(`${HOST} [role=switch]`)}).length === 2`, 15_000);
    const names = await app.run(`[...document.querySelectorAll(${J(`${HOST} .us-tog`)})].map((r) => r.innerText.split('\\n')[0].trim())`);
    assert.deepEqual(names, ["Other browsers", "Dia"], "each switch has its name");
    await app.until(`document.querySelector(${J(`${HOST} [role=switch]`)})?.disabled === false`, 10_000);
    assert.ok(await pressSwitch(app, HOST, "Other browsers"), "the Other browsers switch");
    const dialog = () => app.run(`[...document.querySelectorAll('[role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
    await until(async () => /Let other machines use/.test(await dialog()), 10_000);
    assert.match(await dialog(), /Let other machines use other browsers\?/);
    assert.ok(await press(app, "[role=alertdialog]", /^Cancel$/), "Cancel");
    await sleep(500);
    assert.ok(await press(app, 'section[data-sec-name="Access"]', /Personal & Home/), "the place's row");
    await app.until(`/Your Browser in/.test(${SHEET}?.innerText ?? '')`, 10_000);
    await sleep(500);
    if (await app.run(`${SHEET}.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`)) assert.ok(await pressSwitch(app, ".um-int-sheet", "Every profile"), "Every profile, off");
    await until(async () => /Other browsers\s+None paired yet/.test(await sheetText(app)), 10_000);
    assert.match(await sheetText(app), /Other browsers\s+None paired yet/);
    await closeSheet(app);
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
    const ROW = `document.querySelector('ul[aria-label="Access by place"] button[aria-label^="Your Browser in Harbor launch: "]')`;
    const lands = async (what) => {
      await app.until(`!!${ROW} && document.activeElement === ${ROW}`, 5_000).catch(async () => assert.fail(`${what}: the keyboard is on ${await app.run(`document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.tagName`)}`));
      await sleep(700);
      assert.ok(await app.run(`document.activeElement === ${ROW}`), `${what}: and stays`);
    };
    const opened = async () => {
      assert.ok(await press(app, 'ul[aria-label="Access by place"]', /^Your Browser in Harbor launch: /), "Harbor launch's row");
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
    assert.equal(await app.run(`${ROW}.getAttribute('aria-label')`), "Your Browser in Harbor launch: No access", "a reader hears its access too");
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
    assert.equal(await app.run(`${ROW}.getAttribute('aria-label')`), "Your Browser in Harbor launch: Every profile, standard", "its new access");
  } finally {
    await app.close();
  }
});
