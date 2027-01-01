// The hosting CLIs signed in through the browser (Fly.io, Railway, Netlify, Heroku, PlanetScale), driven as a member
// drives them: only a hub that offers them (`feat:integration_dev_clis_native_login`) lists any of the five; the sheet
// opens its page once pressed, says "again" only after that, and draws a clock only where the program said how long; Fly.io
// finishes by itself or with the code its page shows; Heroku says where it may be approved from; and a sign-in that
// comes to nothing leaves nothing behind.
//
// The record's own commands go to the real hub and are read back from its rows; the machine's are stood in for
// (integrations-stand-in.mjs, integrations-paste-code-stand-in.mjs), so nothing reaches a vendor and no tab opens.
//
//   CHROME=… node --test test/integrations-dev-clis-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { DEVICE, GOOD, PASTE } from "./integrations-paste-code-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

const rows = (app, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const made = (app, id) => ({ connections: rows(app, "integration_connection").filter((c) => c.integration_id === id).length, profiles: rows(app, "integration_profile").filter((p) => p.integration_id === id).length });
const until = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
const words = (app) => app.run(`document.querySelector('.u-sheet')?.innerText ?? ''`);
const buttons = (app) => app.run(`[...document.querySelectorAll('.u-sheet .u-sheet-f button')].filter((b) => b.getClientRects().length).map((b) => ({ t: b.textContent.trim(), off: b.disabled }))`);
const press = (app, re, scope = ".u-sheet") =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && (re.test(b.textContent.trim()) || re.test(b.getAttribute('aria-label') ?? ''))).at(-1); if (!b) return false; b.click(); return true; })()`);
const sent = (app, name) => app.run(`globalThis.__pasteSent.filter((s) => s.name === ${J(name)}).map((s) => s.args)`);
const FIELD = ".u-sheet .um-int-paste input";
const paste = async (app, code) => {
  await app.run(`(() => { const f = document.querySelector(${J(FIELD)}); f.focus(); f.select(); return true; })()`);
  await app.send("Input.insertText", { text: code });
  await sleep(120);
};

const PART = "integration_dev_clis_native_login";
const FIVE = { flyctl: "Fly.io", railway: "Railway", netlify: "Netlify", heroku: "Heroku", planetscale: "PlanetScale" };
const IDS = Object.keys(FIVE);

/** The app on a hub as a Stable build is, which offers the five; with `offered: false`, on one told to hold them back. `signal` (the test's own) stops it. */
async function world({ offered = true, signal }) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(offered ? {} : { PILL_HUB_FEATURES: `-${PART}` });
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PASTE });
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__pasteSent)", 30_000);
  await app.until("Array.isArray(globalThis.__pill?.the?.()?.status?.features)", 30_000);
  assert.equal(await app.run(`__pill.the().status.features.includes(${J(`feat:${PART}`)})`), offered);
  return app;
}

/** Which of these Settings → Integrations lists on a shelf, once it has drawn `beside`. */
async function listed(app, shelf, beside) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["all", shelf] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page [data-detail-key="int:${beside}"]')`, 20_000);
  await sleep(300);
  return app.run(`${J(IDS)}.filter((id) => !!document.querySelector('.us-page [data-detail-key="int:' + id + '"]'))`);
}

/** The integration's setup sheet, open over its page. */
async function openSetup(app, id) {
  await app.run(`(globalThis.__deviceEnd = "", __pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await sleep(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await sleep(300);
}
const close = async (app) => {
  await sleep(600); // past the other half of a double press
  assert.ok(await press(app, /^Done$|^Close$|^Cancel$/), await words(app));
  assert.ok(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`))), "closed");
};
const labels = async (app) => (await buttons(app)).map((b) => b.t);
const opened = (app) => app.run("globalThis.__pasteOpened");
/** Get sign-in link (or a code), to its page shown and nothing opened yet. */
async function toPage(app, id) {
  const before = (await opened(app)).length;
  assert.ok(await press(app, /^Get sign-in link$|^Get a code$|^Try again$|^Get a new link$/), await words(app));
  assert.ok(await until(async () => (await labels(app)).includes(`Open ${FIVE[id]}`)), `${id}: ${await words(app)}`);
  assert.equal((await opened(app)).length, before, `${id}: its page opens when asked, never by itself`);
}
const nothingLeft = async (app, id) => {
  assert.ok(await until(() => { const m = made(app, id); return m.connections === 0 && m.profiles === 0; }), `${id} taken back: ${J(made(app, id))}`);
};
const name = (app) => app.run(`document.querySelector('.u-sheet input')?.value ?? ''`);

test("a hub that does not offer them lists none of the five, and their sheets are not in the catalog", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world({ offered: false, signal: t.signal });
  try {
    assert.deepEqual(await listed(app, "software_cloud", "gitlab"), []);
    for (const id of IDS) {
      await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
      assert.ok(await until(async () => /not in the catalog/.test(await words(app))), `${id}: ${await words(app)}`);
      assert.deepEqual(await labels(app), ["Close"], `${id}: no way in`);
      await close(app);
      assert.deepEqual(made(app, id), { connections: 0, profiles: 0 }, id);
    }
    assert.deepEqual(await app.run("[globalThis.__pasteSent.length, globalThis.__pasteOpened.length]"), [0, 0], "nothing sent, and no page opened");
  } finally {
    await app.close();
  }
});

test("a hub that offers them lists all five; each opens on its browser sign-in, its token one pick away", { skip: why || false, timeout: 240_000 }, async (t) => {
  const app = await world({ signal: t.signal });
  try {
    assert.deepEqual(await listed(app, "software_cloud", "gitlab"), IDS);
    for (const id of IDS) {
      await openSetup(app, id);
      const text = await words(app);
      assert.match(text, /How to connect/, id);
      assert.match(text, /Browser sign-in/, id);
      assert.doesNotMatch(text, /Pill gets|Pill asks|Expires in/, `${id}: nothing idle said first`);
      const first = DEVICE[id].device_code ? "Get a code" : "Get sign-in link";
      assert.ok((await labels(app)).includes(first), `${id}: ${J(await labels(app))}`);
      await toPage(app, id);
      const shown = await words(app);
      // Only PlanetScale's program says how long its code works.
      assert.equal(/Expires in/.test(shown), id === "planetscale", `${id}: ${shown}`);
      if (DEVICE[id].device_code) assert.match(shown, /Confirm it at /, `${id}: its page has the code filled in`);
      assert.ok(await press(app, new RegExp(`^Open ${FIVE[id].replace(".", "\\.")}$`)));
      assert.ok(await until(async () => (await labels(app)).includes(`Open ${FIVE[id]} again`)), `${id}: again, once it was opened`);
      assert.equal((await opened(app)).at(-1), DEVICE[id].verification_uri, id);
      await app.run(`(globalThis.__deviceEnd = "done", true)`);
      assert.ok(await until(async () => /Profile name/.test(await words(app))), `${id}: ${await words(app)}`);
      assert.equal(await name(app), "Personal", `${id}: never named after the way in`);
      assert.deepEqual(made(app, id), { connections: 1, profiles: 1 }, id);
      assert.equal(rows(app, "integration_profile").find((p) => p.integration_id === id).provider, "browser", id);
      await close(app);
    }
    assert.equal((await sent(app, "integration.owner_step")).length, 0, "no second step where the first finished");
  } finally {
    await app.close();
  }
});

test("Fly.io: the code its page shows is taken at the field; one turned down may be pasted again", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world({ signal: t.signal });
  try {
    await openSetup(app, "flyctl");
    await toPage(app, "flyctl");
    assert.ok(await until(() => app.run(`!!document.querySelector(${J(FIELD)})`)), await words(app));
    assert.match(await words(app), /If Fly\.io shows a code, paste it here/);
    assert.ok(!(await labels(app)).includes("Finish sign-in"), "nothing to finish with yet: the page is what comes first");
    await paste(app, "two words");
    assert.ok(await press(app, /^Finish sign-in$/));
    assert.ok(await until(async () => /no spaces/.test(await words(app))), await words(app));
    assert.equal((await sent(app, "integration.owner_step")).length, 0);

    await paste(app, "fly-too-early");
    assert.ok(await press(app, /^Finish sign-in$/));
    assert.ok(await until(async () => /That code did not work\. Check it, then paste it again\./.test(await words(app))), await words(app));
    assert.doesNotMatch(await words(app), /Error:|approved yet/, "never the program's own error");
    assert.equal(await app.run(`document.querySelector(${J(FIELD)})?.value`), "", "the field is back, the code sent not kept in it");
    assert.deepEqual(made(app, "flyctl"), { connections: 1, profiles: 1 }, "still signing in");

    await paste(app, `  ${GOOD} `);
    assert.ok(await press(app, /^Finish sign-in$/));
    assert.ok(await until(async () => /Profile name/.test(await words(app))), `connected: ${await words(app)}`);
    assert.equal(await name(app), "Personal");
    const calls = await app.run(`globalThis.__pasteSent.map((s) => s.name).filter((n) => !/poll/.test(n))`);
    assert.deepEqual(calls, ["integration.owner_step_start", "integration.owner_step_cancel", "integration.owner_step", "integration.owner_step"], "its waiting program ends before the code is given");
    const [, last] = await sent(app, "integration.owner_step");
    const profile = rows(app, "integration_profile").find((p) => p.integration_id === "flyctl");
    assert.deepEqual([last.step, last.code, last.provider, last.profile_id], ["login_complete", GOOD, "browser", profile.id]);
    assert.equal(await app.run(`document.documentElement.outerHTML.includes(${J(GOOD)})`), false, "the code is nowhere on the page");
  } finally {
    await app.close();
  }
});

test("a code turned down at Fly.io, then Stop waiting: nothing is left behind", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world({ signal: t.signal });
  try {
    await openSetup(app, "flyctl");
    await toPage(app, "flyctl");
    await paste(app, "fly-wrong");
    assert.ok(await press(app, /^Finish sign-in$/));
    assert.ok(await until(async () => /That code did not work\. Check it, then paste it again\./.test(await words(app))), await words(app));
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, /^Stop waiting$/));
    assert.ok(await until(async () => (await labels(app)).includes("Get sign-in link")), await words(app));
    await nothingLeft(app, "flyctl");
  } finally {
    await app.close();
  }
});

test("Heroku says where it may be approved from; not approved, run out and tried again are said plainly", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world({ signal: t.signal });
  try {
    await openSetup(app, "heroku");
    // The demo's machine is another one than the browser's: the member may be on another network.
    assert.match(await words(app), /Heroku only accepts approval from the same network as .+\./);
    await toPage(app, "heroku");
    assert.match(await words(app), /Approve access on .+'s network/);
    await app.run(`(globalThis.__deviceEnd = "failed", true)`);
    assert.ok(await until(async () => /The sign-in was not approved\./.test(await words(app))), await words(app));
    assert.doesNotMatch(await words(app), /exit code/);
    // Where it may be approved from may be why it was not: still said.
    assert.match(await words(app), /Heroku only accepts approval from the same network as .+\./);
    await nothingLeft(app, "heroku");

    await app.run(`(globalThis.__deviceEnd = "", true)`);
    await toPage(app, "heroku");
    await app.run(`(globalThis.__deviceEnd = "expired", true)`);
    assert.ok(await until(async () => /This sign-in link expired\./.test(await words(app))), await words(app));
    await nothingLeft(app, "heroku");
    await app.run(`(globalThis.__deviceEnd = "", true)`);
    // The press is the new start itself: no first screen to press through again.
    await toPage(app, "heroku");
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, /^Stop waiting$/));
    await nothingLeft(app, "heroku");
  } finally {
    await app.close();
  }
});
