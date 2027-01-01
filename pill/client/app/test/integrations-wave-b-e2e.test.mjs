// Integrations Wave B against a real hub, driven as a member drives it (UI quality gate Layer 2, Review 1 P2-13): the
// wire between the sheets and the hub, which source-regex pins cannot see.
//
// The record's own commands (integration.connect, profile_add, profile_update, profile_remove, disconnect,
// set_access, resolve_access_request) go to the real hub and are read back from its rows. The calls a real machine
// answers with its own CLI (integration.install, profile_secret_set / _clear, profile_test, owner_step, the
// extension's steps and reads) cannot be answered by the demo's stand-in node, so the page's own line to its sync
// worker stands in for them: each is kept with its arguments (`__wbSent`) and answered as Track 1's node answers
// (waves/active #13134). What is checked is what the screens send:
//
// - "Test and connect" hands the secrets to the profile the hub just made, by its id (P1-1), and only the keys the
//   manifest declares; the last step's rename keeps the slug the secrets are kept under (P1-3); removing the
//   profile forgets its secrets before the record lets it go (P1-2).
// - A vault's setup sends only the manifest's fields and secrets: no `unlock_ttl_secs`, and a master password is
//   never handed to the durable secret store (P1-5).
// - Your Browser binds the profile with `fields: { browser_id, browser_app, browser_name }`, never `browser`; Revoke
//   names that `browser_id`; a browser the machine says is offline reads "Not answering" (P1-4).
// - An access request answered Grant, Allow once and Deny, in Inbox and on the thread's card (no Dismiss there).
// - A Git profile's page, and "Make a key" never claims a key that is not there (P2-7).
//
//   CHROME=… node --test test/integrations-wave-b-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { STUB, recordOf } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const MANIFESTS = resolve(here, "../../../plugins/integrations");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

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
/** A profile's Git settings, as the record keeps them (`git_config`). */
const gitOf = (p) => p?.git_config ?? p?.git;
const createdId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? null;
const manifest = (id) => JSON.parse(readFileSync(resolve(MANIFESTS, id, "pill-plugin.json"), "utf8"));
/** Every name an integration's sign-in declares: its fields and its secrets, beside its ways in's. */
function declared(id) {
  const a = manifest(id).auth ?? {};
  const ways = [a, ...(a.providers ?? [])];
  return { fields: new Set(ways.flatMap((w) => (w.fields ?? []).map((f) => f.name))), secrets: new Set(ways.flatMap((w) => (w.secrets ?? []).map((s) => s.name))) };
}
/** Every key, at any depth, of a value. */
const keysDeep = (v, out = new Set()) => {
  if (v && typeof v === "object") for (const [k, x] of Object.entries(v)) (out.add(k), keysDeep(x, out));
  return out;
};

/** Puts the stand-in in the page, before the app, and loads the page again. */
async function stub(app, o = {}) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB(o) });
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__wbSent)", 30_000);
}
const sentList = (app) => app.run("globalThis.__wbSent");
const go = (app, screen, project = null) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
const settings = (app, ...path) => go(app, { kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const SHEET = `document.querySelector('.u-sheet')`;
/**
 * Presses the button in `scope` whose words (or label) match, the last such when several, as a mouse does (a real
 * press at its middle, so a control that listens for the pointer takes it too); false when none.
 */
async function press(app, scope, words) {
  const at = await app.run(`(() => {
    const re = ${words instanceof RegExp ? `new RegExp(${J(words.source)}, ${J(words.flags)})` : `null`};
    const want = ${J(words instanceof RegExp ? "" : words)};
    const all = [...document.querySelectorAll(${J(`${scope} button, ${scope} a[role=button], ${scope} [role=tab], ${scope} [role=radio]`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true');
    const hit = all.filter((b) => { const t = (b.textContent || '').trim(), l = b.getAttribute('aria-label') || ''; return re ? re.test(t) || re.test(l) : t === want || l === want; });
    const b = hit.at(-1); if (!b) return null; b.scrollIntoView({ block: 'center' });
    const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (!at) return false;
  // What the presses hit, for a press that did nothing (`pressedSays`): a page that moves under one is missed by it.
  await app.run(`(globalThis.__hits ??= (() => {
    const hits = [];
    for (const kind of ["pointerdown", "click"]) addEventListener(kind, (e) => hits.push([kind, location.hash.slice(0, 60), (e.target.closest?.("button, a")?.textContent ?? e.target.tagName).trim().slice(0, 60), Math.round(e.clientX), Math.round(e.clientY)].join(" ")), true);
    return hits;
  })(), true)`);
  await sleep(120);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}
/** What the last presses hit, and the page and asks as they stand: for a failure's words alone. */
const pressedSays = async (app) =>
  J(await app.run(`({ hits: (globalThis.__hits ?? []).slice(-6), hash: location.hash, main: !!document.querySelector(".main"), body: document.body.innerText.slice(0, 500), asks: [...document.querySelectorAll("details[data-kind=ask]")].map((c) => [c.dataset.id, c.dataset.state, c.innerText.slice(0, 160)]) })`));
/** Presses the page's primary (Connect, Add, Set up) once it is there to press (the title comes before the rows and machines it waits on); false when none comes. */
const pagePrimary = (app, ms = 10_000) =>
  until(() => app.run(`(() => { const b = [...document.querySelectorAll('.us-page .u-btn.pri, .us-page button.pri')].find((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true'); if (!b) return false; b.click(); return true; })()`), ms);
/** The sheet's own primary, in its foot. */
const sheetPrimary = (app) => app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn.pri, .u-sheet .u-btn.pri')].filter((b) => b.getClientRects().length).at(-1); if (!b || b.disabled) return b ? 'disabled' : false; b.click(); return (b.textContent || '').trim(); })()`);
/** Types into the element `sel` (its first visible match) as a keyboard does. */
async function type(app, sel, text, { clear = true } = {}) {
  const ok = await app.run(`(() => { const el = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length); if (!el) return false; el.scrollIntoView({ block: 'center' }); el.focus(); ${clear ? "el.select?.();" : ""} return true; })()`);
  if (!ok) return false;
  if (clear) await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 }));
  await app.send("Input.insertText", { text });
  await sleep(80);
  return true;
}
const bodyText = (app) => app.run("document.body.innerText");
async function waitSent(app, name, ms = 15_000, pred = () => true, from = 0) {
  const end = Date.now() + ms;
  for (;;) {
    const hit = (await sentList(app)).slice(from).filter((s) => s.name === name && pred(s));
    if (hit.length) return hit;
    if (Date.now() > end) throw new Error(`never sent ${name}: ${J((await sentList(app)).map((s) => s.name))}`);
    await sleep(100);
  }
}
const until = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
/** A machine the sheets can put it on: a connected node of the demo's. */
function studioOf(hub) {
  const nodes = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  return nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
}

// ------------------------------------------------------------------ a key: Test and connect, rename, remove

test("Test and connect: the secrets go to the profile the hub made, by its id; a rename keeps its slug; Remove forgets them first", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    await stub(app);
    const want = declared("contabo");
    step("Contabo's sheet");
    await settings(app, "contabo");
    await app.until(PAGE, 15_000);
    assert.ok(await pagePrimary(app), "Contabo's page has a primary to connect it");
    await app.until(`!!${SHEET}`, 10_000);
    await sleep(400);
    // Its plain fields (the client ID and the API user's address), then every sealed secret (the client's and the user's).
    assert.ok(await type(app, '.u-sheet input[placeholder="INT-12345678"]', "INT-e2e-12345678"), "the client ID is a plain field");
    assert.ok(await type(app, '.u-sheet input[placeholder="you@example.com"]', "e2e@example.com"), "the API user is a plain field");
    const boxes = await app.run(`document.querySelectorAll('.u-sheet textarea.um-secret-in').length`);
    assert.equal(boxes, want.secrets.size, "the sheet asks for each of the manifest's secrets in a sealed field");
    assert.ok(boxes >= 2, "more than one");
    for (let i = 0; i < boxes; i++) {
      await app.run(`(() => { const t = document.querySelectorAll('.u-sheet textarea.um-secret-in')[${i}]; t.scrollIntoView({ block: 'center' }); t.focus(); return true; })()`);
      await app.send("Input.insertText", { text: "e2e0".repeat(8 + i) });
    }
    await sleep(200);
    assert.ok(await press(app, ".u-sheet", /^(Test and connect|Connect)$/), "the sheet offers Test and connect");
    const [set] = await waitSent(app, "integration.profile_secret_set").catch(async (e) => {
      throw new Error(`${e.message}\nthe sheet said: ${await app.run(`document.querySelector('.u-sheet')?.innerText ?? '(no sheet)'`)}`);
    });
    // P1-1: the id is the profile row the hub made, never "".
    const made = rows(app.hub, "integration_profile").filter((p) => p.integration_id === "contabo");
    assert.equal(made.length, 1, `one Contabo profile made: ${J(made)}`);
    assert.ok(set.args.profile_id, `profile_secret_set names a profile: ${J({ ...set.args, secrets: Object.keys(set.args.secrets ?? {}) })}`);
    assert.equal(set.args.profile_id, made[0].id, "the secrets go to the profile the hub made, by its id");
    assert.equal(set.args.integration_id, "contabo");
    for (const k of Object.keys(set.args.secrets ?? {})) assert.ok(want.secrets.has(k), `only the manifest's secrets are handed over (${k})`);
    const [tested] = await waitSent(app, "integration.profile_test");
    assert.equal(tested.args.profile_id, made[0].id, "the test runs on that profile");
    // The profile_add sent nothing secret and only declared fields.
    const add = (await sentList(app)).find((s) => s.name === "integration.profile_add");
    assert.ok(add, "a profile was added");
    for (const k of Object.keys(add.args.fields ?? {})) assert.ok(want.fields.has(k), `profile_add fields are the manifest's (${k})`);
    assert.ok(!J(add.args).includes("e2e0e2e0"), "no secret in the record's command");
    // The last step: a name, then Done.
    await until(() => app.run(`!!document.querySelector('.u-sheet input, .u-sheet textarea:not(.um-secret-in)') && /Connected/.test(document.querySelector('.u-sheet')?.innerText ?? '')`), 10_000);
    assert.match(await app.run(`document.querySelector('.u-sheet')?.innerText ?? ''`), /Connected/, "the sheet reaches its last step");
    assert.doesNotMatch(await bodyText(app), /did not connect|could not|Try again/i, "no refusal on the way");
    const slugBefore = made[0].slug;
    step("rename at the last step");
    assert.ok(await type(app, ".u-sheet input:not([type=hidden]):not([type=checkbox])", "Ops e2e"), "the last step has the profile's name");
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, ".u-sheet", /^Done$/), "Done");
    const [upd] = await waitSent(app, "integration.profile_update", 10_000, (s) => s.args.name === "Ops e2e");
    assert.ok(!("slug" in upd.args), `a rename sends the name alone, never a new slug (P1-3): ${J(upd.args)}`);
    await until(() => rows(app.hub, "integration_profile").find((p) => p.id === made[0].id)?.name === "Ops e2e", 10_000);
    const renamed = rows(app.hub, "integration_profile").find((p) => p.id === made[0].id);
    assert.equal(renamed?.name, "Ops e2e");
    assert.equal(renamed?.slug, slugBefore, "the slug the machine keeps its secrets under stays");
    await app.until(`!${SHEET}`, 10_000).catch(() => {});

    step("remove: its secrets forgotten before the record lets it go");
    await settings(app, "contabo", slugBefore);
    await app.until(PAGE, 15_000);
    assert.ok(await until(() => press(app, ".us-page", /^(Remove|Disconnect)/), 10_000), "the profile's page has Remove");
    await sleep(400);
    assert.ok(await until(() => press(app, ".u-sheet, [role=dialog], [role=alertdialog]", /^(Remove|Disconnect)/), 10_000), "its confirm");
    const gone = await waitSent(app, "integration.profile_secret_clear", 10_000);
    assert.equal(gone[0].args.profile_id, made[0].id, "the secrets of that profile are forgotten");
    await until(async () => (await sentList(app)).some((s) => s.name === "integration.profile_remove" || s.name === "integration.disconnect"), 10_000);
    const list = await sentList(app);
    const clearAt = list.findIndex((s) => s.name === "integration.profile_secret_clear");
    const recordAt = list.findIndex((s) => s.name === "integration.profile_remove" || s.name === "integration.disconnect");
    assert.ok(recordAt > clearAt, `secrets are cleared before the profile goes: ${J(list.map((s) => s.name))}`);
    await until(() => !rows(app.hub, "integration_profile").some((p) => p.id === made[0].id), 10_000);
    assert.ok(!rows(app.hub, "integration_profile").some((p) => p.id === made[0].id), "the profile is gone from the record");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ a first sign-in whose address was mistyped

test("Email: an address mistyped at a first sign-in is put right in the same sheet; the hub keeps one profile, the right one", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  const emails = () => rows(app.hub, "integration_profile").filter((p) => p.integration_id === "emails");
  const ADDRESS = ".u-sheet input[type=email]";
  const sheetSays = () => app.run(`document.querySelector('.u-sheet')?.innerText ?? '(no sheet)'`);
  const fill = async (address, password) => {
    assert.ok(await type(app, ADDRESS, address), `the address has a field: ${await sheetSays()}`);
    assert.ok(await type(app, '.u-sheet .um-int-f[data-k="password"] textarea.um-secret-in', password, { clear: false }), "and the password its sealed one");
  };
  try {
    await stub(app);
    step("Email's sheet, iCloud chosen");
    await settings(app, "emails");
    await app.until(PAGE, 15_000);
    assert.ok(await pagePrimary(app), "Email's page has a primary to connect it");
    await app.until(`!!${SHEET}`, 10_000);
    await sleep(400);
    assert.ok(await press(app, ".u-sheet", /^iCloud/), `iCloud is one of the ways in: ${await sheetSays()}`);
    assert.ok(await until(() => app.run(`!!document.querySelector(${J(ADDRESS)})`), 10_000), `its form asks for the address: ${await sheetSays()}`);

    step("the address mistyped: the check fails, and the profile made is kept");
    await app.run(`(globalThis.__wbFail["integration.profile_test"] = "imap.mail.me.com did not accept that sign-in", true)`);
    await fill("jnae@icloud.com", "e2e0-e2e0-e2e0-e2e0");
    assert.ok(await press(app, ".u-sheet", /^Test and connect$/));
    await waitSent(app, "integration.profile_test");
    await until(() => app.run(`!!document.querySelector('.u-sheet .u-note.fault')`), 10_000);
    const [first, ...none] = emails();
    assert.deepEqual([first?.fields?.email, none.length], ["jnae@icloud.com", 0], J(emails()));

    step("the hub itself refuses to move that profile to another account");
    const moved = cmd(app.hub, "integration.profile_update", { profile: first.id, fields: { email: "jane@icloud.com" } });
    assert.match(J(moved), /Add a new profile to connect a different account/);

    step("tried again with the password alone missing: the form asks for it, and nothing is sent");
    const from = (await sentList(app)).length;
    assert.ok(await type(app, ADDRESS, "jane@icloud.com"));
    assert.ok(await press(app, ".u-sheet", /^(Test and connect|Try again)$/), await sheetSays());
    await sleep(600);
    assert.deepEqual((await sentList(app)).slice(from).map((c) => c.name), [], "no call goes out without a password");

    step("put right, password and all: signed in");
    await app.run(`(delete globalThis.__wbFail["integration.profile_test"], true)`);
    assert.ok(await type(app, '.u-sheet .um-int-f[data-k="password"] textarea.um-secret-in', "e2e1-e2e1-e2e1-e2e1", { clear: false }));
    assert.ok(await press(app, ".u-sheet", /^(Test and connect|Try again)$/), await sheetSays());
    await until(() => app.run(`/Connected/.test(document.querySelector('.u-sheet')?.innerText ?? '')`), 15_000);
    assert.match(await sheetSays(), /Connected/, "the sheet reaches its last step");
    const sent = (await sentList(app)).slice(from);
    const order = sent.map((c) => c.name.replace("integration.", "")).filter((n) => /^profile_/.test(n) && n !== "profile_secrets_status");
    assert.deepEqual(order, ["profile_secret_clear", "profile_remove", "profile_add", "profile_secret_set", "profile_test", "profile_update"], "the first goes, secrets first, and only then is a new one made");
    await until(() => emails().length === 1 && emails()[0].id !== first.id, 10_000);
    const [now, ...more] = emails();
    assert.deepEqual([now.fields?.email, now.provider, now.name, now.slug, more.length], ["jane@icloud.com", "icloud", first.name, first.slug, 0], J(emails()));
    assert.equal(sent.find((c) => c.name === "integration.profile_secret_set").args.profile_id, now.id, "the password goes to the new one");
    // Signed in, the account that answered is written on the new one, and nothing else of it: never another account's values over the first.
    assert.deepEqual(sent.find((c) => c.name === "integration.profile_update").args, { profile: now.id, account_label: "jane@icloud.com" });
    assert.equal(rows(app.hub, "integration_connection").filter((c) => c.integration_id === "emails").length, 1, "on the one connection");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ a vault (P1-5)

test("a vault's setup sends only the manifest's fields and secrets; the master password is never stored", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    await stub(app);
    const want = declared("bitwarden");
    await settings(app, "bitwarden");
    await app.until(PAGE, 15_000);
    assert.ok(await pagePrimary(app), "Bitwarden's page has a primary");
    await app.until(`!!${SHEET}`, 10_000);
    await sleep(400);
    // Its non-secret fields (client_id; the server left empty), then every sealed field.
    const inputs = await app.run(`[...document.querySelectorAll('.u-sheet input.u-input:not([type=hidden]):not([type=checkbox]):not([type=radio])')].filter((e) => e.getClientRects().length).map((e) => e.getAttribute('aria-label') || e.name || e.id)`);
    step(`fields: ${J(inputs)}`);
    await app.run(`(() => { const el = [...document.querySelectorAll('.u-sheet input.u-input')].find((e) => /client_id|client id/i.test((e.closest('label, .um-int-f, .u-field')?.innerText ?? '') + (e.getAttribute('aria-label') ?? ''))); el?.focus(); return !!el; })()`);
    await app.send("Input.insertText", { text: "user.e2e-client-id" });
    const boxes = await app.run(`document.querySelectorAll('.u-sheet textarea.um-secret-in').length`);
    for (let i = 0; i < boxes; i++) {
      const label = await app.run(`(document.querySelectorAll('.u-sheet textarea.um-secret-in')[${i}].closest('.um-int-f, .um-secret, label')?.innerText ?? '')`);
      await app.run(`(() => { const t = document.querySelectorAll('.u-sheet textarea.um-secret-in')[${i}]; t.scrollIntoView({ block: 'center' }); t.focus(); return true; })()`);
      await app.send("Input.insertText", { text: /master|password|unlock/i.test(label) ? "MASTER-PW-e2e-never-kept" : `e2e-client-secret-${i}` });
    }
    await sleep(200);
    const pressed = await sheetPrimary(app);
    step(`pressed: ${pressed}`);
    // What the sheet says as it goes, beside what it sent: a sheet that closes on its own shows here.
    const trace = [];
    for (let i = 0; i < 16; i++) {
      await sleep(250);
      trace.push(`${i * 250}ms ${(await sentList(app)).map((x) => x.name.replace("integration.", "")).join(",")} | ${(await app.run(`document.querySelector('.u-sheet')?.innerText ?? '(closed)'`)).replace(/\s+/g, " ").slice(-160)}`);
    }
    for (const t of trace) step(`trace: ${t}`);
    const list = await sentList(app);
    step(`sent: ${J(list.map((s) => s.name))}`);
    for (const s of list) {
      const keys = keysDeep(s.args);
      assert.ok(!keys.has("unlock_ttl_secs"), `${s.name} carries no unlock_ttl_secs`);
      assert.ok(!keys.has("vault_password"), `${s.name} carries no undeclared vault_password`);
    }
    for (const s of list.filter((x) => x.name === "integration.profile_add" || x.name === "integration.profile_update")) {
      for (const k of Object.keys(s.args.fields ?? {})) assert.ok(want.fields.has(k), `${s.name} fields are the manifest's (${k})`);
    }
    for (const s of list.filter((x) => x.name === "integration.profile_secret_set")) {
      for (const k of Object.keys(s.args.secrets ?? {})) assert.ok(want.secrets.has(k), `profile_secret_set holds only the manifest's secrets (${k})`);
      assert.ok(!J(s.args).includes("MASTER-PW-e2e-never-kept"), "the master password is never handed to the durable secret store");
    }
    // The sign-in reached the machine: its secret handed to the profile the hub made, then the vault's own login.
    const vaultProfile = rows(app.hub, "integration_profile").find((p) => p.integration_id === "bitwarden");
    const set = list.find((x) => x.name === "integration.profile_secret_set");
    assert.ok(set, `the client_secret is handed over: ${trace.at(-1)}`);
    assert.ok(vaultProfile && set.args.profile_id === vaultProfile.id, `to the profile the hub made: ${J(set.args.profile_id)} vs ${J(vaultProfile?.id)}`);
    assert.ok(list.some((x) => x.name === "integration.owner_step" && x.args.step === "login"), "then the vault's own login runs on the machine");
    for (const s of list.filter((x) => !x.name.startsWith("read:") && x.name !== "integration.owner_step")) assert.ok(!J(s.args).includes("MASTER-PW-e2e-never-kept"), `the master password is in no ${s.name}`);
  } finally {
    await app.close();
  }
});

// The unlock per lease (NI-W4) is `Hidden` in the hub's table (`features.rs`): on a hub that is not told to offer it
// (every live one, until it is promoted) nothing of it is drawn, and Settings reads as it did before there was one.

/** What Settings says of both vaults, signed in and locked: the integration's page, its profile's, and a new sign-in. */
async function vaultsSay(app) {
  const said = {};
  for (const [id, fields] of [["bitwarden", { client_id: "user.e2e" }], ["openbao", { address: "https://bao.northfield.example:8200" }]]) {
    const node = studioOf(app.hub).id;
    const k = cmd(app.hub, "integration.connect", { integration_id: id, default_node_id: node });
    assert.ok(k.ok !== false, J(k).slice(0, 300));
    const p = cmd(app.hub, "integration.profile_add", { integration_id: id, name: "Work", capability_tier: "standard", node_id: node, fields });
    assert.ok(p.ok !== false, J(p).slice(0, 300));
    signInSeeded(HUB, app.hub, (r) => r.integration_id === id);
    const row = rows(app.hub, "integration_profile").find((r) => r.integration_id === id);
    execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile: row.id, auth_state: "locked" }), "--as-hub", "--data", app.hub]);
    const status = (section) =>
      app.run(`(() => { const r = [...document.querySelectorAll('section[data-sec-name="${section}"] .us-row')].find((e) => /^Status/.test(e.textContent.trim())); return { says: r?.querySelector('.us-row-v')?.textContent.trim() ?? '', cannot: /cannot unlock it from here yet/.test(r?.textContent ?? '') }; })()`);
    const shows = `!!document.querySelector('.um-int-vault')`;
    await settings(app, id);
    await app.until(`${PAGE} && !!document.querySelector('section[data-sec-name="Health"]') && /Status/.test(document.querySelector('section[data-sec-name="Health"]').innerText)`, 15_000);
    await sleep(500);
    const page = { status: await status("Health"), row: await app.run(shows) };
    await settings(app, id, row.slug);
    await app.until(`${PAGE} && /Status/.test(document.querySelector('section[data-sec-name="Sign-in"]')?.innerText ?? '')`, 15_000);
    await sleep(500);
    const profile = { status: await status("Sign-in"), row: await app.run(shows) };
    await settings(app, id);
    await app.until(`${PAGE} && !!document.querySelector('section[data-sec-name="Profiles"]')`, 15_000);
    assert.ok(await until(() => press(app, 'section[data-sec-name="Profiles"]', "New profile"), 10_000), `${id}: New profile`);
    await app.until(`!!${SHEET}`, 10_000);
    await sleep(500);
    const sheet = await app.run(`document.querySelector('.u-sheet').innerText`);
    said[id] = { page, profile, token: await app.run(`!!document.querySelector('.u-sheet .um-int-vt')`), perLease: /Each time in Inbox/i.test(sheet), cannot: /cannot unlock/i.test(sheet) };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!${SHEET}`, 10_000);
  }
  return said;
}

for (const [name, env, want] of [
  [
    "a hub that does not offer the unlock per lease shows none of it in Settings",
    { PILL_HUB_FEATURES: "-vault_lease" },
    // Both pages say why under Status, in the same line (Wave 4A).
    () => ({ page: { status: { says: "Disconnected", cannot: true }, row: false }, profile: { status: { says: "Disconnected", cannot: true }, row: false }, token: false, perLease: false, cannot: true }),
  ],
  [
    "a hub told nothing offers it, and shows each vault Connected, with its Vault row, and OpenBao's verify token",
    {},
    (id) => ({ page: { status: { says: "Connected", cannot: false }, row: true }, profile: { status: { says: "Connected", cannot: false }, row: true }, token: id === "openbao", perLease: true, cannot: false }),
  ],
]) {
  test(`NI-W4: ${name}`, { skip: why || false }, async (t) => {
    const had = process.env.PILL_DEMO_HUB_ENV;
    process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), ...env });
    let app;
    try {
      app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
    } finally {
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    }
    try {
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
      const said = await vaultsSay(app);
      step(J(said));
      for (const id of ["bitwarden", "openbao"]) assert.deepEqual(said[id], want(id), id);
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ Your Browser (P1-4, N1, N2, N5)
// The stand-in holds every extension step and read to Track 1's hub preconditions (`owners_profile`, `pair_node`):
// what it refuses is kept in `__wbRefused`, and none may be refused here.

/** The stand-in's refusals so far, and every extension step and read since `from` (an index into `__wbSent`). */
const refusedOf = (app) => app.run("globalThis.__wbRefused");
const pairCalls = async (app, from = 0) => (await sentList(app)).slice(from).filter((s) => s.name === "integration.extension_pair" || s.name === "read:integration.extension_pair");
/** The machine's checklist with these browsers answering, each paired or not. */
const pairPollOf = (browsers) => ({ kind: "pair_status", helper_installed: true, daemon_running: true, extension_connected: true, paired: browsers.some((b) => b.paired), browsers, detected_browsers: browsers.map((b) => b.name) });
const CHROME = { name: "Chrome", app: "Google Chrome", browser_id: "chrome-e2e", paired: true, online: true };
/** Chrome with the extension added, and no link pasted into it yet. */
const CHROME_ADDED = { ...CHROME, paired: false };
const EDGE = { name: "Edge", app: "Microsoft Edge", browser_id: "edge-e2e", paired: true, online: true };
const ybProfiles = (hub) => rows(hub, "integration_profile").filter((p) => p.integration_id === "your-browser");
const ybConn = (hub) => rows(hub, "integration_connection").find((c) => c.integration_id === "your-browser");

/**
 * From the page: the sheet open, through Continue, the link copied and pasted into the browser (the machine's checklist
 * is then `paired`), the test and Connect. Answers the test step sent.
 */
async function pairThrough(app, paired) {
  await app.until(`!!${SHEET}`, 10_000);
  await sleep(500);
  // The Decide half's Continue, offered only once the workspace has loaded ("Add browser" starts there too); or the
  // rows, where the sheet starts at them itself ("Pair another browser", and pairing one again).
  const READY = `[...document.querySelectorAll('.u-sheet button')].filter((b) => b.getClientRects().length && !b.disabled).map((b) => b.textContent.trim()).find((t) => t === 'Continue' || t === 'Copy link')`;
  const ready = await until(() => app.run(READY), 15_000);
  assert.ok(ready, `Continue or Copy link: ${await app.run(`document.querySelector('.u-sheet')?.innerText`)}`);
  if (ready === "Continue") await press(app, ".u-sheet", "Continue");
  assert.ok(await until(() => press(app, ".um-int-pairrows", /^Copy link$/), 15_000), `Copy link: ${await app.run(`document.querySelector('.u-sheet')?.innerText`)}`);
  await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "start" && !s.refused);
  await app.run(`(globalThis.__wbPoll = ${J(paired)}, true)`);
  // The test starts on its own once the machine says a browser is paired; a "Test again" is pressed if it is offered.
  const tested = await waitSent(app, "integration.extension_pair", 15_000, (s) => s.args.step === "test" && !s.refused).catch(async () => {
    if (await press(app, ".u-sheet", /^Test/)) return waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "test" && !s.refused);
    throw new Error(`the rows never tested: ${await app.run(`document.querySelector('.u-sheet')?.innerText`)} refused: ${J(await refusedOf(app))}`);
  });
  await until(() => app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet .u-btn.pri')].at(-1); return !!b && !b.disabled && b.textContent.trim() === 'Connect'; })()`), 10_000);
  assert.equal(await sheetPrimary(app), "Connect");
  return tested.at(-1);
}

test("Your Browser on a workspace with none: the connection and the profile are made on the machine before the tool is added or polled (N1)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    assert.ok(studio, "the demo has a machine");
    assert.equal(ybConn(app.hub), undefined, "no Your Browser yet");
    await stub(app, { poll: pairPollOf([CHROME_ADDED]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await settings(app, "your-browser");
    await app.until(PAGE, 15_000);
    step("Connect Your Browser, fresh");
    assert.ok((await until(() => press(app, ".us-page", /^(Connect|Set up|Add Your Browser|Pair)/), 10_000)) || (await pagePrimary(app)), "Your Browser's page offers to connect it");
    const test0 = await pairThrough(app, pairPollOf([CHROME]));
    const list = await sentList(app);
    const at = (pred) => list.findIndex(pred);
    const conn = at((s) => s.name === "integration.connect");
    const add = at((s) => s.name === "integration.profile_add");
    const install = at((s) => s.name === "integration.install");
    // The sheet reads which browsers the machine has as it opens, naming the machine alone (no profile yet): the
    // first poll of the new browser's setup is the first that names its profile.
    const poll = at((s) => s.name === "read:integration.extension_pair" && s.args.step === "poll" && !!s.args.profile);
    assert.ok(list.some((s) => s.name === "read:integration.extension_pair" && s.args.node === studio.id && !s.args.profile), "the machine's browsers are read before anything is connected there");
    step(`order: connect ${conn} profile_add ${add} install ${install} poll ${poll}`);
    assert.ok(conn >= 0 && add > conn && install > add && poll > install, `the connection, then the profile, then the tool, then the poll: ${J(list.map((s) => s.name))}`);
    assert.equal(list[conn].args.default_node, studio.id, "the connection is on the chosen machine");
    assert.equal(list[add].args.node, studio.id, "the profile is on the chosen machine");
    assert.ok(!list[add].args.fields?.browser_id, "bound only once a browser answers");
    const pid = await until(() => ybProfiles(app.hub)[0]?.id, 10_000);
    assert.ok(pid, "the record took the profile");
    for (const c of await pairCalls(app)) if (!(c.name.startsWith("read:") && c.args.node && !c.args.profile)) assert.equal(c.args.profile, pid, `every step names the profile: ${J(c)}`);
    assert.equal(test0.args.browser_id, "chrome-e2e");
    assert.deepEqual(await refusedOf(app), [], "nothing refused by the hub's preconditions");
    const [bind] = await waitSent(app, "integration.profile_update", 10_000, (s) => s.args.profile === pid && !!s.args.fields);
    assert.deepEqual(bind.args.fields, { browser_id: "chrome-e2e", browser_app: "Google Chrome", browser_name: "Chrome" }, "Track 1's BOUND_BROWSER_FIELDS alone, at Connect");
    await until(() => ybProfiles(app.hub).some((p) => p.fields?.browser_id === "chrome-e2e"), 10_000);
    const k = ybConn(app.hub);
    assert.equal(k?.default_node_id, studio.id);
    const p = ybProfiles(app.hub);
    assert.equal(p.length, 1);
    assert.equal(p[0].node_id, studio.id);
    await sleep(600); // past the other half of a double press
    if (await app.run(`!!${SHEET}`)) await press(app, ".u-sheet", /^Done$/);
  } finally {
    await app.close();
  }
});

test("Your Browser with two browsers: each named on every step, polled and tested one by one, paired again and revoked; a machine that is away never holds a removal up (N2)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    assert.ok(studio, "the demo has a machine");
    // A browser already paired there (Edge): the new one makes two, so every unnamed step would be refused.
    const k = cmd(app.hub, "integration.connect", { integration_id: "your-browser" });
    const edge = cmd(app.hub, "integration.profile_add", { integration_id: "your-browser", name: "Edge", account_label: `Edge on ${studio.name}`, node: studio.id, capability_tier: "read_only", fields: { browser_id: "edge-e2e", browser_app: "Microsoft Edge", browser_name: "Edge" } });
    step(`seeded: connect ${J(k).slice(0, 120)} edge ${J(edge).slice(0, 160)}`);
    const edgeId = createdId(edge) ?? ybProfiles(app.hub)[0]?.id;
    assert.ok(edgeId, "Edge is seeded");
    // Paired already: a new profile starts unchecked until a check passes (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    assert.deepEqual(signInSeeded(HUB, app.hub, (p) => p.id === edgeId).refused, [], "Edge seeded as paired");
    await stub(app, { poll: pairPollOf([EDGE, CHROME_ADDED]), here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await settings(app, "your-browser");
    await app.until(PAGE, 15_000);
    step("Add browser");
    const from = (await sentList(app)).length;
    assert.ok((await until(() => press(app, ".us-page", /^(Add browser|Pair another browser|Add Your Browser|Set up|Connect)/), 10_000)) || (await pagePrimary(app)), "Your Browser's page offers to add a browser");
    const tested = await pairThrough(app, pairPollOf([EDGE, CHROME]));
    const [add] = await waitSent(app, "integration.profile_add", 10_000);
    assert.equal(add.args.node, studio.id, "the new browser's profile is on the chosen machine");
    assert.ok(!("browser" in (add.args.fields ?? {})), `never fields.browser: ${J(add.args.fields)}`);
    const chromeId = await until(() => ybProfiles(app.hub).find((p) => p.id !== edgeId)?.id, 10_000);
    assert.ok(chromeId, "the record took the new profile");
    // The page's own polls of Edge, and the sheet's read of the machine's browsers (the machine named, no profile yet).
    const sheetCalls = (await pairCalls(app, from)).filter((c) => !(c.name.startsWith("read:") && (c.args.profile === edgeId || (c.args.node && !c.args.profile))));
    for (const c of sheetCalls) assert.equal(c.args.profile, chromeId, `the sheet names the new browser's profile on every step: ${J(c)}`);
    assert.equal(tested.args.browser_id, "chrome-e2e", `the test names the browser that answered: ${J(tested.args)}`);
    const [bind] = await waitSent(app, "integration.profile_update", 10_000, (s) => s.args.profile === chromeId && !!s.args.fields);
    for (const key of Object.keys(bind.args.fields)) assert.ok(["browser_id", "browser_app", "browser_name"].includes(key), `only the bound browser's fields: ${J(bind.args.fields)}`);
    assert.equal(bind.args.fields.browser_id, "chrome-e2e", "bound to the browser that answered");
    await until(() => ybProfiles(app.hub).some((p) => p.fields?.browser_id === "chrome-e2e"), 10_000);
    const chrome = ybProfiles(app.hub).find((p) => p.fields?.browser_id === "chrome-e2e");
    assert.ok(chrome, "the record took the binding (Track 1's BOUND_BROWSER_FIELDS)");
    await sleep(600); // past the other half of a double press
    if (await app.run(`!!${SHEET}`)) await press(app, ".u-sheet", /^Done$/);
    await app.until(`!${SHEET}`, 10_000).catch(() => {});

    step("the page polls each browser by its profile; an offline one reads Not answering");
    await app.run(`(globalThis.__wbPoll = { ...globalThis.__wbPoll, browsers: globalThis.__wbPoll.browsers.map((b) => b.browser_id === 'edge-e2e' ? { ...b, online: false } : b) }, true)`);
    const look = (await sentList(app)).length;
    await settings(app, "your-browser");
    await app.until(PAGE, 15_000);
    await until(async () => {
      const named = new Set((await pairCalls(app, look)).filter((c) => c.name.startsWith("read:")).map((c) => c.args.profile));
      return named.has(edgeId) && named.has(chrome.id);
    }, 15_000);
    const polls = (await pairCalls(app, look)).filter((c) => c.name.startsWith("read:"));
    assert.ok(polls.length >= 2 && polls.every((c) => c.args.profile === edgeId || c.args.profile === chrome.id), `one poll for each browser, each named: ${J(polls.map((c) => c.args))}`);
    const mute = await until(() => app.run(`/, not answering$/m.test(document.querySelector('.us-page section[data-sec-name="Profiles"]')?.innerText ?? '')`), 15_000);
    assert.ok(mute, `an offline browser's row says it is not answering: ${(await app.run(`document.querySelector('.us-page')?.innerText ?? ''`)).slice(0, 600)}`);
    step("Test connection: each browser by its profile");
    const before = (await sentList(app)).length;
    assert.ok(await until(() => press(app, 'section[data-sec-name="Health"]', /^Test connection$/), 10_000), "Health offers Test connection");
    await until(async () => (await pairCalls(app, before)).filter((c) => c.args.step === "test").length >= 2, 10_000);
    const tests = (await pairCalls(app, before)).filter((c) => c.args.step === "test");
    assert.deepEqual(new Set(tests.map((c) => c.args.profile)), new Set([edgeId, chrome.id]), `one test for each browser: ${J(tests.map((c) => c.args))}`);
    for (const t of tests) assert.equal(t.args.browser_id, t.args.profile === edgeId ? "edge-e2e" : "chrome-e2e");
    assert.deepEqual(await refusedOf(app), [], "nothing refused by the hub's preconditions");

    step("Pair Edge again (a raise from Read-only signs in again): every step names Edge's profile");
    // Chrome was made at Standard (the default); Edge was seeded Read-only, so raising it asks for a new pairing.
    const edgeRow = ybProfiles(app.hub).find((p) => p.id === edgeId);
    await settings(app, "your-browser", edgeRow.slug);
    await app.until(PAGE, 15_000);
    const again0 = (await sentList(app)).length;
    assert.ok(await until(() => press(app, 'section[data-sec-name="Can do"]', "Standard"), 10_000), `the browser's level can be raised: ${await app.run(`document.querySelector('section[data-sec-name="Can do"]')?.outerHTML.slice(0, 600) ?? 'no Can do'`)}`);
    await sleep(400);
    assert.ok(await until(() => press(app, ".u-sheet, [role=dialog], [role=alertdialog]", /^Sign in again$/), 10_000), "the raise asks for a sign-in");
    await app.until(`!!${SHEET}`, 10_000);
    const againTest = await waitSent(app, "integration.extension_pair", 15_000, (s) => s.args.step === "test" && s.args.profile === edgeId, again0);
    assert.equal(againTest[0].args.browser_id, "edge-e2e", "the test names Edge");
    await until(() => app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet .u-btn.pri')].at(-1); return !!b && !b.disabled && b.textContent.trim() === 'Connect'; })()`), 10_000);
    assert.equal(await sheetPrimary(app), "Connect");
    await waitSent(app, "integration.profile_update", 10_000, (s) => s.args.profile === edgeId && !!s.args.fields, again0);
    for (const c of await pairCalls(app, again0)) assert.equal(c.args.profile, edgeId, `pair again names Edge's profile: ${J(c)}`);
    assert.deepEqual(await refusedOf(app), [], "nothing refused while pairing again");
    await app.until(`!${SHEET}`, 10_000).catch(() => {});

    step("Revoke Chrome, one of two: its profile and browser named");
    await settings(app, "your-browser", chrome.slug);
    await app.until(PAGE, 15_000);
    assert.ok(await until(() => press(app, ".us-page", /^Revoke pairing/), 10_000), "the browser's page has Revoke pairing");
    await sleep(400);
    assert.ok(await until(() => press(app, ".u-sheet, [role=dialog], [role=alertdialog]", /^(Revoke|Remove)/), 10_000), "its confirm");
    const [rev] = await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "revoke");
    assert.equal(rev.args.browser_id, "chrome-e2e", `Revoke names the browser: ${J(rev.args)}`);
    assert.equal(rev.args.profile, chrome.id, `and its profile: ${J(rev.args)}`);
    assert.ok(!rev.refused, `not refused: ${rev.refused}`);
    await until(() => !ybProfiles(app.hub).some((p) => p.id === chrome.id), 10_000);
    assert.deepEqual(ybProfiles(app.hub).map((p) => p.id), [edgeId], "Chrome alone is gone");

    step("a machine that is away: Edge is still removed, and the toast says what stayed there");
    await app.run(`(globalThis.__wbAway = [${J(studio.id)}], true)`);
    await settings(app, "your-browser", ybProfiles(app.hub)[0].slug);
    await app.until(PAGE, 15_000);
    assert.ok(await until(() => press(app, ".us-page", /^Disconnect Your Browser$/), 10_000), "the last browser's page disconnects");
    await sleep(400);
    assert.ok(await until(() => press(app, ".u-sheet, [role=dialog], [role=alertdialog]", /^(Revoke|Remove|Disconnect)/), 10_000), "its confirm");
    const [gone] = await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === "revoke" && s.args.profile === edgeId);
    assert.match(String(gone.refused ?? ""), /is away/, "the machine was away");
    await until(() => !ybConn(app.hub) && !ybProfiles(app.hub).length, 10_000);
    assert.equal(ybProfiles(app.hub).length, 0, "removed all the same (left: true)");
    // Each toast's title and, under it, its second line, where what stayed behind is said (`doneToast`). Chrome's and
    // Edge's may still be up, so it waits for this one's.
    const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((i) => [...i.querySelectorAll('.u-toast-t, .u-toast-s')].map((x) => x.textContent.trim()).join(': ')).join(' | ')`);
    const honest = /Your Browser disconnected: [^|]*not connected/;
    let said = "";
    await until(async () => honest.test((said = await toasts())), 5_000);
    assert.match(said, honest, `an honest toast: ${said}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ access requests

// Review 2 of the host-proof polish (P2-1's latch, behavioural; and finding out bounded): a sync reconnect mid-setup takes the workspace's
// `loaded()` away and back. The rows, Connect and Back, and the focus stay through it (the last known answer is
// latched), and a step that may carry the proof (Open store, Copy link) sends nothing until `hubIsHereSoon` holds again.
test("Your Browser while the workspace is not loaded: the note after the wait at the start; through a reconnect mid-setup the rows, Connect, Back and focus stay, and no proof goes before it is back", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const studio = studioOf(app.hub);
    assert.ok(studio, "the demo has a machine");
    await stub(app, { here: studio.id, record: recordOf((k) => rows(app.hub, k)) });
    await settings(app, "your-browser");
    await app.until(PAGE, 15_000);
    // Opened while the line is behind (offline, or a large workspace's first catch-up): finding out is bounded. No
    // Continue and no note at first; the note on where to finish once the step's own wait is over; Continue, and no
    // note, once the workspace is back.
    step("the sheet opened while the workspace is not loaded");
    const CONTINUE = `[...document.querySelectorAll('.u-sheet button')].some((b) => b.textContent.trim() === 'Continue' && !b.disabled)`;
    const AWAY = `/Open Pill on/.test(document.querySelector('.u-sheet')?.innerText ?? '')`;
    // The page's Connect, then behind in the same task: the sheet's first look finds the workspace not loaded. (The page
    // itself offers Connect only once its rows have loaded, so it is pressed before the line goes behind.)
    await until(() => app.run(`!!document.querySelector('.us-page .u-btn.pri, .us-page button.pri')`), 15_000);
    const opening = await app.run(`(() => {
      const all = [...document.querySelectorAll('.us-page button')].filter((b) => b.getClientRects().length && !b.disabled);
      const b = all.find((b) => /^(Connect|Set up|Add Your Browser|Pair)/.test((b.textContent || '').trim())) ?? document.querySelector('.us-page .u-btn.pri, .us-page button.pri');
      if (!b) return 'no button';
      b.click();
      return globalThis.__wbBehind(true) ? 'ok' : 'no status';
    })()`);
    assert.equal(opening, "ok", "Your Browser's page offers to connect it, and the page has had a status to say again");
    await app.until(`!!${SHEET}`, 10_000);
    const opened = Date.now();
    await sleep(500);
    assert.deepEqual([await app.run(CONTINUE), await app.run(AWAY)], [false, false], "still finding out: no Continue, no note");
    const away = await until(() => app.run(AWAY), 6_000);
    assert.ok(away, `the note shows once the wait is over: ${await app.run("document.querySelector('.u-sheet')?.innerText")}`);
    assert.ok(Date.now() - opened >= 1_500, "not before the step's own wait (HUB_HERE_WAIT_MS)");
    assert.equal(await app.run(CONTINUE), false, "and no Continue while it is not known here");
    await app.run("globalThis.__wbBehind(false)");
    await until(() => app.run(CONTINUE), 10_000);
    assert.equal(await app.run(AWAY), false, "the note goes once the rows can run here");
    assert.ok(await press(app, ".u-sheet", "Continue"), "Continue is offered at the machine");
    const ROW = (re) => `[...document.querySelectorAll('.u-sheet .um-int-pairrows button')].find((b) => ${re}.test(b.textContent.trim()) && !b.disabled)`;
    await until(() => app.run(`!!${ROW("/^Open /")}`), 15_000);
    /** What stays through a reconnect: the rows, the foot's Connect and Back, the focused button, and no note to go elsewhere. */
    const standing = () =>
      app.run(`(() => {
        const foot = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim());
        const a = document.activeElement;
        return { rows: !!document.querySelector('.u-sheet .um-int-pairrows'), connect: foot.includes('Connect'), back: foot.includes('Back'),
          focus: a === globalThis.__wbFocused && !!a?.isConnected, away: /Open Pill on/.test(document.querySelector('.u-sheet')?.innerText ?? '') };
      })()`);
    const kept = { rows: true, connect: true, back: true, focus: true, away: false };

    /** A reconnect around one press: held behind, the press, nothing sent while behind, then caught up and sent with the proof. */
    async function throughReconnect(button, stepName) {
      assert.ok(await app.run(`(() => { const b = ${ROW(button)}; if (!b) return false; b.focus(); globalThis.__wbFocused = b; return document.activeElement === b; })()`), `${stepName}: its button is there and takes the focus`);
      assert.deepEqual(await standing(), kept, `${stepName}: before the reconnect`);
      const from = (await sentList(app)).length;
      assert.ok(await app.run("globalThis.__wbBehind(true)"), "the page has had a status to say again");
      await sleep(400);
      assert.equal(await app.run("__pill.the().status?.caughtUp ?? null"), false, `${stepName}: the page reads the line as behind`);
      assert.deepEqual(await standing(), kept, `${stepName}: the rows, Connect, Back and focus stay while the workspace is not loaded`);
      // The press, held behind: the step waits on `hubIsHereSoon` and nothing goes, with the proof or without it.
      assert.ok(await app.run(`(() => { const b = ${ROW(button)}; if (!b) return false; b.click(); return true; })()`), `${stepName}: pressed`);
      await sleep(600);
      const early = (await pairCalls(app, from)).filter((s) => s.name === "integration.extension_pair" && s.args.step === stepName);
      assert.deepEqual(early, [], `${stepName}: nothing sent while the workspace is not loaded`);
      const back = await app.run("(globalThis.__wbBehind(false), Date.now())");
      const [sent] = await waitSent(app, "integration.extension_pair", 10_000, (s) => s.args.step === stepName, from);
      assert.ok(sent.at >= back, `${stepName}: sent only once caught up again (${sent.at} vs ${back})`);
      assert.equal(sent.args.host_proof, "e2e-host-proof", `${stepName}: with this machine's proof, once its hub is known to be here`);
      assert.ok(!sent.refused, `${stepName}: taken by the hub's preconditions (${sent.refused})`);
      const after = await standing();
      assert.deepEqual({ ...after, focus: true }, { ...kept, focus: true }, `${stepName}: the rows, Connect and Back after it`);
      // Its button may have gone with the step: the focus is then on what comes next, never the sheet's own box.
      await sleep(400);
      assert.equal(await app.run(`(() => { const a = document.activeElement, s = document.querySelector('.um-int-sheet'); return a !== s && !!s?.contains(a); })()`), true, `${stepName}: the focus is on a control in the sheet`);
    }

    step("a store page that did not open, as the hub sends it: it says what failed, never to open Pill where the member already is");
    const FAULT = `[...document.querySelectorAll('.u-sheet .u-note.fault')].map((n) => n.innerText.trim()).join(' | ')`;
    await app.run(`(globalThis.__wbFail["integration.extension_pair"] = "the store failed: chrome did not open the store page", true)`);
    assert.ok(await press(app, ".u-sheet .um-int-pairrows", /^Open /), "Open store pressed");
    await until(() => app.run(FAULT), 10_000);
    assert.equal(await app.run(FAULT), "Chrome Web Store could not be opened. Try again.");
    assert.ok(await app.run(`!!${ROW("/^Open /")}`), "and it can be pressed again");
    assert.equal(await app.run(AWAY), false, "nothing says to open Pill on this machine");
    assert.ok(await until(() => app.run(`[...document.querySelectorAll('[aria-live], [role=status], [role=alert]')].some((n) => n.textContent.trim() === "Chrome Web Store could not be opened. Try again.")`), 5_000), "said aloud too");
    await app.run(`(delete globalThis.__wbFail["integration.extension_pair"], true)`);

    step("Open store, through a reconnect");
    await throughReconnect("/^Open /", "open_store");
    step("Copy link, through a reconnect");
    await app.run(`(globalThis.__wbPoll = ${J({ kind: "pair_status", helper_installed: true, daemon_running: true, extension_connected: true, paired: false, browsers: [], detected_browsers: ["Chrome"] })}, true)`);
    await until(() => app.run(`!!${ROW("/^Copy link$/")}`), 15_000);
    await throughReconnect("/^Copy link$/", "start");
    assert.deepEqual(await refusedOf(app), [], "nothing refused by the hub's preconditions");
    if (await app.run(`!!${SHEET}`)) await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  } finally {
    await app.close();
  }
});

test("an access request answered Grant in Inbox, Allow once and Deny on the thread's card (which has no Dismiss)", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    const studio = studioOf(hub);
    const project = app.world.projects[0];
    cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard" });
    // Signed in: an unchecked profile is used by nothing, so no thread could ask for access to it (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    assert.deepEqual(signInSeeded(HUB, hub).refused, [], "Work seeded as signed in");
    const threads = [];
    for (const title of ["Grant e2e", "Once e2e", "Deny e2e"]) {
      const t = createdId(cmd(hub, "thread.create", { project: project ?? null, title, harness: "claude-code" }));
      assert.ok(t, `a thread (${title})`);
      cmd(hub, "thread.send", { thread: t, text: "show me integrations" });
      threads.push(t);
    }
    const reqOf = (t) => rows(hub, "integration_access_request").find((r) => r.thread === t);
    await until(() => threads.every(reqOf), 60_000);
    for (const t of threads) assert.ok(reqOf(t), `the thread's agent asked for access (${t})`);
    await stub(app);

    step("Grant, from its page in Inbox");
    const g = reqOf(threads[0]);
    await app.run(`(location.hash = ${J(`#/needs/${g.id}`)}, true)`);
    await until(() => app.run(`[...document.querySelectorAll('button')].some((b) => /^Grant to /.test(b.textContent.trim()))`), 15_000);
    assert.ok(await press(app, ".main", /^Grant to /), "the page's primary grants to the place");
    const [gs] = await waitSent(app, "integration.resolve_access_request", 10_000, (s) => s.args.request === g.id);
    assert.equal(gs.args.decision, "grant_to_project");
    await until(() => reqOf(threads[0])?.decision === "grant_to_project", 10_000);
    assert.equal(reqOf(threads[0])?.decision, "grant_to_project", "the record took Grant");
    assert.ok(rows(hub, "integration_access").some((p) => p.integration_id === "github" && p.place?.project === project), "the project may now use GitHub");

    for (const [i, words, decision] of [[1, "Allow once", "allow_once"], [2, "Deny", "deny"]]) {
      step(`${words}, on the thread's card`);
      const r = reqOf(threads[i]);
      await go(app, { kind: "thread", id: threads[i] }, project ?? null);
      // The target thread's own card, open, before anything is pressed: the last thread's card may still be drawn for a
      // moment after the address changes (#14629, #14632), so the card is found by its request's id, never by a word.
      const CARD = `details[data-kind="ask"][data-id=${J(r.id)}][data-state="open"]`;
      await until(() => app.run(`[...document.querySelectorAll(${J(CARD)} + ' button')].some((b) => b.textContent.trim() === ${J(words)})`), 20_000);
      const card = await app.run(`(() => { const c = document.querySelector(${J(CARD)}); return c ? [...c.querySelectorAll('button')].map((x) => x.textContent.trim()) : null; })()`);
      assert.ok(card && card.includes("Deny") && !card.includes("Dismiss"), `the thread's card has no Dismiss (Ruling 2): ${J(card)}`);
      assert.ok(await press(app, CARD, words), words);
      const [s] = await waitSent(app, "integration.resolve_access_request", 10_000, (x) => x.args.request === r.id).catch(async (e) => {
        throw new Error(`${e.message}\nsent: ${J((await sentList(app)).filter((x) => x.name.includes("resolve")).map((x) => x.args))}\npressed: ${await pressedSays(app)}\npage: ${(await app.run("document.querySelector('.main')?.innerText ?? ''")).slice(0, 800)}`);
      });
      assert.equal(s.args.decision, decision);
      await until(() => reqOf(threads[i])?.decision === decision, 10_000);
      assert.equal(reqOf(threads[i])?.decision, decision, `the record took ${words}`);
    }
    assert.ok(rows(hub, "integration_thread_grant").some((x) => x.thread === threads[1]), "Allow once is a grant for that thread alone");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ a Git profile (P2-7)

test("a Git profile's page: its Git section, and Make a key never claims a key that is not there", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    const studio = studioOf(hub);
    cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    const work = createdId(cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "https", prs_enabled: true } }));
    assert.ok(work, "a GitHub profile with Git settings");
    assert.deepEqual(signInSeeded(HUB, hub, (p) => p.id === work).refused, [], "Work seeded as signed in");
    await stub(app);
    await settings(app, "github", "work");
    await app.until(PAGE, 15_000);
    await until(() => app.run(`[...document.querySelectorAll('.us-page h2')].some((h) => /^Git\\b/.test(h.textContent.trim()))`), 10_000);
    assert.ok(await app.run(`[...document.querySelectorAll('.us-page h2')].some((h) => /^Git\\b/.test(h.textContent.trim()))`), "the profile's page has its Git section");
    // SSH with no key known: a confirm that says Pill makes none, then the choice saved, and no key claimed.
    const ssh = await press(app, '[aria-label="Clone with"]', "SSH");
    assert.ok(ssh, `Clone with offers SSH: ${await app.run(`document.getElementById('int-git')?.outerHTML?.slice(0, 1500) ?? [...document.querySelectorAll('.us-page h2')].map((h) => h.textContent).join(' | ')`)}`);
    await sleep(400);
    assert.ok(await until(() => press(app, ".u-sheet, [role=dialog], [role=alertdialog]", /^(Use SSH|Make a key)$/), 10_000), `the SSH confirm: ${await bodyText(app)}`);
    await until(() => gitOf(rows(hub, "integration_profile").find((x) => x.id === work))?.clone_mode === "ssh", 10_000);
    const p = rows(hub, "integration_profile").find((x) => x.id === work);
    assert.equal(gitOf(p)?.clone_mode, "ssh", `the choice is saved on the profile: ${J(gitOf(p))} sent ${J((await sentList(app)).filter((x) => x.name === "integration.profile_update").map((x) => x.args))} page ${(await app.run("document.querySelector('.us-page')?.innerText ?? ''")).replace(/\s+/g, " ").slice(0, 600)}`);
    await sleep(1500);
    const text = await bodyText(app);
    if (!gitOf(p)?.ssh_key_summary) {
      assert.doesNotMatch(text, /SSH key added/, "no key was made, so none is said to be added");
      assert.doesNotMatch(text, /Being made/, "no key stays 'Being made' when nothing makes it");
    }
  } finally {
    await app.close();
  }
});
