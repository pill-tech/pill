// Built-in Flighty's one-click sign-in against a real hub, driven as a member drives it (waves/active #26461). The
// record's own commands (connect, profile add and update, profile remove) go to the real hub and are read back from its
// rows. What a Mac answers itself (`integration.install`, `profile_secret_import`, `profile_test`) is stood in for on
// the page's line to its sync worker (integrations-stand-in.mjs), and the demo's Linux machines read as a Mac or as
// Linux (`OS_AS`, from `localStorage["stand-in-os"]`). Pinned:
//
// - On a Mac the sheet starts on "Flighty app on this Mac": one press, Connect from Flighty app, makes the profile on
//   that way, has the machine read the app (no secret sent), tests it, and says "Connected as" the app's account name,
//   which the hub then keeps on the profile.
// - Signed in again, "Refresh from Flighty app" reads the app again and keeps the account's new name; an older
//   pasted-token profile refreshes from the app too, the way named beside the call.
// - A refusal (Full Disk Access) is said as the machine says it, the pasted way is one press away, and what the sheet
//   made is taken back: no profile is left behind it.
// - On Linux the sheet starts on Account token; the Mac app's way named there cannot be pressed and says it needs a Mac.
//
//   CHROME=… node --test test/integrations-flighty-signin-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { OS_AS, STUB } from "./integrations-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";
const ID = "flighty";
const TCC = "macOS blocked Pill from reading Flighty's app data. Allow Full Disk Access for Pill in System Settings → Privacy & Security, then try again.";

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
const profiles = (hub) => rows(hub, "integration_profile").filter((p) => p.integration_id === ID);
const SHEET = `!!document.querySelector('.u-sheet')`;
const sheetText = (app) => app.run(`document.querySelector('.u-sheet')?.innerText ?? ''`);
const sent = (app) => app.run("globalThis.__wbSent ?? []");

/** The sheet's foot button whose words match: `{ disabled }`, or null where there is none. */
const footButton = (app, re) =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].filter((b) => b.getClientRects().length && re.test((b.textContent || '').trim())).at(-1); return b ? { disabled: b.disabled } : null; })()`);
const pressFoot = (app, re) =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.click(); return true; })()`);
const until = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};

function unseed(hub) {
  for (const p of profiles(hub)) cmd(hub, "integration.profile_remove", { profile: p.id });
  const c = rows(hub, "integration_connection").find((c) => c.integration_id === ID);
  if (c) cmd(hub, "integration.disconnect", { connection: c.id });
}

/** The page as a machine of `os` would draw it, the stand-in answering what the machine answers. */
async function page(app, os) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  await app.run(`(localStorage.setItem("stand-in-os", ${J(os)}), true)`);
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__wbSent)", 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [ID] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
}
async function openSheet(app, more = {}) {
  await app.run(`__pill.integrations.openSetup(${J({ integration: ID, ...more })})`);
  await app.until(SHEET, 10_000);
  await sleep(500);
}
const closeSheet = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await sleep(300);
};

test("Flighty on a Mac: one press reads the app, tests it and keeps the account; Refresh keeps its new name; an older token profile refreshes from the app", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: OS_AS });
    unseed(app.hub);
    await page(app, "macOS");
    await openSheet(app);
    let words = await sheetText(app);
    for (const w of ["Source", "Flighty app on", "Stored", "Sealed on", "Access", "Read-only", "Flights, gates, delays, friends"]) assert.ok(words.includes(w), `the consent says ${w}: ${words}`);
    assert.ok(!words.includes("Flighty account token"), "no token field on a Mac");
    assert.deepEqual(await footButton(app, /^Connect from Flighty app$/), { disabled: false });
    assert.ok(await pressFoot(app, /^Connect from Flighty app$/));
    await until(async () => (await sheetText(app)).includes("Connected as"));
    words = await sheetText(app);
    assert.match(words, /Connected as Jane Flyer\b/);
    const calls = await sent(app);
    const names = calls.map((s) => s.name);
    const add = calls.find((s) => s.name === "integration.profile_add");
    const read = calls.find((s) => s.name === "integration.profile_secret_import");
    assert.ok(add && read, J(names));
    assert.equal(add.args.provider, "macos_app");
    assert.ok(names.indexOf("integration.profile_add") < names.indexOf("integration.profile_secret_import") && names.indexOf("integration.profile_secret_import") < names.indexOf("integration.profile_test"), J(names));
    assert.ok(!names.includes("integration.profile_secret_set"), "nothing is handed over from the page");
    assert.equal(read.args.provider, "macos_app");
    assert.ok(read.args.profile_id && read.args.node_id, J(read.args));
    assert.deepEqual(Object.keys(read.args).sort(), ["integration_id", "node_id", "profile_id", "provider"], "no secret on the wire");
    const made = await until(() => profiles(app.hub).find((p) => p.id === read.args.profile_id && p.account_label === "Jane Flyer"));
    assert.ok(made, J(profiles(app.hub)));
    assert.equal(made.provider, "macos_app");
    await sleep(600); // past the other half of a double press
    assert.ok(await pressFoot(app, /^Done$/));
    await app.until(`!document.querySelector('.u-sheet')`, 5000);

    // Signed in again: Refresh from Flighty app, the account's new name kept.
    await app.run(`(globalThis.__wbAccount = "Jane Q. Flyer", true)`);
    await openSheet(app, { again: made.id });
    assert.deepEqual(await footButton(app, /^Refresh from Flighty app$/), { disabled: false });
    assert.ok((await sheetText(app)).includes("Jane Flyer"), "the account it signed in as is said");
    assert.ok(await pressFoot(app, /^Refresh from Flighty app$/));
    assert.ok(await until(() => profiles(app.hub).find((p) => p.id === made.id && p.account_label === "Jane Q. Flyer")), "the new name is kept on the profile");
    await app.until(`!document.querySelector('.u-sheet')`, 10_000).catch(() => {});

    // An older pasted-token profile on the same Mac refreshes from the app, the way named beside the call.
    const old = cmd(app.hub, "integration.profile_add", { integration_id: ID, name: "Travel", slug: "travel", account_label: "", capability_tier: "read_only", provider: "token" });
    const oldId = old?.result?.output?.row?.id ?? old?.output?.row?.id ?? "";
    assert.ok(oldId, J(old));
    await page(app, "macOS");
    // The reload starts a fresh page: the stand-in's account name is said again.
    await app.run(`(globalThis.__wbAccount = "Jane Q. Flyer", true)`);
    await openSheet(app, { again: oldId });
    assert.deepEqual(await footButton(app, /^Refresh from Flighty app$/), { disabled: false }, await sheetText(app));
    const before = (await sent(app)).length;
    assert.ok(await pressFoot(app, /^Refresh from Flighty app$/));
    const again = await until(async () => (await sent(app)).slice(before).find((s) => s.name === "integration.profile_secret_import"));
    assert.equal(again.args.profile_id, oldId);
    assert.equal(again.args.provider, "macos_app", "the app's way, over the profile's pasted token");
    assert.ok(await until(() => profiles(app.hub).find((p) => p.id === oldId && p.account_label === "Jane Q. Flyer")));
    await app.until(`!document.querySelector('.u-sheet')`, 10_000).catch(() => {});

    // Review 1 P2-3: the app's own profile, refused on a Mac when signed in again, is offered the pasted way too.
    await app.run(`(globalThis.__wbFail["integration.profile_secret_import"] = ${J(TCC)}, true)`);
    await openSheet(app, { again: made.id });
    assert.ok(await pressFoot(app, /^Refresh from Flighty app$/));
    await until(async () => (await sheetText(app)).includes("Full Disk Access"));
    assert.deepEqual(await footButton(app, /^Use Account token$/), { disabled: false }, await sheetText(app));
    assert.ok(profiles(app.hub).some((p) => p.id === made.id), "a profile signed in again is never taken back");
    assert.ok(await pressFoot(app, /^Use Account token$/));
    await until(async () => (await sheetText(app)).includes("Flighty account token"));
    await closeSheet(app);
    await app.run(`(delete globalThis.__wbFail["integration.profile_secret_import"], true)`);

    // And on Linux, the app's profile signed in again starts on the pasted token.
    await page(app, "Linux");
    await openSheet(app, { again: made.id });
    const linuxAgain = await sheetText(app);
    assert.ok(linuxAgain.includes("Flighty account token") || (await footButton(app, /^Use Account token$/)), linuxAgain);
    await closeSheet(app);
  } finally {
    unseed(app.hub);
    await app.close();
  }
});

test("Flighty refused on a Mac says why as the machine does, offers the pasted way, and takes back what it made; Linux starts on the token", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: OS_AS });
    unseed(app.hub);
    await page(app, "macOS");
    await app.run(`(globalThis.__wbFail["integration.profile_secret_import"] = ${J(TCC)}, true)`);
    await openSheet(app);
    assert.ok(await pressFoot(app, /^Connect from Flighty app$/));
    await until(async () => (await sheetText(app)).includes("Full Disk Access"));
    const words = await sheetText(app);
    assert.ok(words.includes("macOS blocked Pill from reading Flighty's app data. Allow Full Disk Access for Pill in System Settings → Privacy & Security, then try again"), words);
    assert.deepEqual(await footButton(app, /^Use Account token$/), { disabled: false }, "the pasted way, one press away");
    assert.deepEqual(await footButton(app, /^Connect from Flighty app$/), { disabled: false }, "and the app's, to try again once allowed");
    const names = (await sent(app)).map((s) => s.name);
    const failedAt = names.indexOf("integration.profile_secret_import");
    assert.ok(failedAt > 0 && names.indexOf("integration.profile_test") === -1, J(names));
    assert.ok(await until(async () => (await sent(app)).slice(failedAt).some((s) => s.name === "integration.profile_remove")), "what it made is taken back");
    assert.ok(await until(() => profiles(app.hub).length === 0), J(profiles(app.hub)));
    assert.ok(await pressFoot(app, /^Use Account token$/));
    await until(async () => (await sheetText(app)).includes("Flighty account token"));
    await closeSheet(app);

    // Linux: Account token first; the Mac app's way, named, cannot be pressed and says it needs a Mac.
    unseed(app.hub);
    await page(app, "Linux");
    await openSheet(app);
    const linux = await sheetText(app);
    assert.ok(linux.includes("Flighty account token"), linux);
    assert.equal(await footButton(app, /^Connect from Flighty app$/), null);
    await closeSheet(app);
    await openSheet(app, { provider: "macos_app" });
    assert.deepEqual(await footButton(app, /^Connect from Flighty app$/), { disabled: true });
    const needs = await sheetText(app);
    assert.ok(needs.includes("Needs a Mac") && needs.includes("Use Account token"), needs);
  } finally {
    unseed(app.hub);
    await app.close();
  }
});
