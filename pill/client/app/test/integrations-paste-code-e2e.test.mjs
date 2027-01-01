// A sign-in finished with a pasted code (Google Cloud's and Firebase's Google account), driven as a member drives it:
// the page opens once by itself, one field takes the code its page shows, and the code goes to the machine once, by the
// way the integration takes it (a live session's input; a second step). A code that does not work, a refusal, Stop
// waiting and Escape each leave nothing behind: no code on the sheet, no connection and no profile on the hub.
//
// Only where the hub offers it (`feat:integration_code_sign_in`): every hub does with nothing told, the demo's Stable one
// too. On one told not to, and on one from before the command, neither is listed.
//
// The record's own commands go to the real hub and are read back from its rows; the machine's are stood in for
// (integrations-stand-in.mjs, integrations-paste-code-stand-in.mjs), so nothing reaches Google and no tab opens.
//
//   CHROME=… node --test test/integrations-paste-code-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { saidAt } from "./product-features.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { GOOD, OFFLINE, OFFLINE_SAYS, OLD_HUB, PAGES, PASTE, SESSION } from "./integrations-paste-code-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

const rows = (app, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const hub = (app, name, args) => execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: "ignore" });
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
const key = async (app, name, code) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code, ...(name === "Enter" && type === "keyDown" ? { text: "\r" } : {}) });
};

const OFFERED = "feat:integration_code_sign_in";
const TAKES = "integration_owner_step_input";
/** What the hub's welcome said, once it has come: the catalog is drawn by it. */
const said = async (app) => {
  await app.until("Array.isArray(globalThis.__pill?.the?.()?.status?.features)", 30_000);
  return app.run("[...__pill.the().status.features]");
};

/** The app on a hub as a Stable build is, which offers the sign-in; with `offered: false`, on one told not to. */
async function world(t, { offered = true } = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(offered ? {} : { PILL_HUB_FEATURES: "-integration_code_sign_in" });
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PASTE });
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__pasteSent)", 30_000);
  await said(app);
  return app;
}

/** Which of these Settings → Integrations lists under Software & Cloud, where each of them is filed. */
async function listed(app, ids) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["all", "software_cloud"] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page [data-detail-key="int:gitlab"]')`, 20_000);
  await sleep(300);
  return app.run(`${J(ids)}.filter((id) => !!document.querySelector('.us-page [data-detail-key="int:' + id + '"]'))`);
}

/** Neither is anywhere a member would find it, nor opens by its address or a link to its sheet; and nothing is sent. */
async function nowhere(app) {
  assert.deepEqual(await listed(app, ["gcp", "firebase", "aws", "github"]), ["aws", "github"], "their neighbours alone");
  for (const [id, name] of [["gcp", "Google Cloud"], ["firebase", "Firebase"]]) {
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
    assert.ok(await until(() => app.run(`(document.querySelector('.us-page')?.innerText ?? '').includes('Nothing at this address')`)), `${id}: ${await app.run("document.querySelector('.us-page')?.innerText ?? ''")}`);
    assert.equal(await app.run(`(document.querySelector('.us-page')?.innerText ?? '').includes(${J(name)})`), false, `${id}: not named`);
    // Its sheet, asked for by name from the area's first page: the address above draws no sheet at all.
    await listed(app, []);
    await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
    assert.ok(await until(async () => /not in the catalog/.test(await words(app))), `${id}: ${await words(app)}`);
    assert.deepEqual((await buttons(app)).map((b) => b.t), ["Close"], `${id}: no way in`);
    assert.ok(await press(app, /^Close$/));
    assert.ok(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`))), `${id}: closed`);
    assert.deepEqual(made(app, id), { connections: 0, profiles: 0 }, id);
  }
  assert.deepEqual(await app.run("[globalThis.__pasteSent.length, globalThis.__pasteOpened.length]"), [0, 0], "nothing sent, and no page opened");
}

/** The two ways in, as their control draws them: each one's name, and whether it is the one chosen. */
const waysIn = (app) => app.run(`[...document.querySelectorAll('.u-sheet [data-k=provider] .u-seg [data-slot=segmented-control-item]')].map((b) => [b.textContent.trim(), b.getAttribute('aria-checked') === 'true' || b.getAttribute('aria-pressed') === 'true' || b.getAttribute('aria-selected') === 'true'])`);

/** The integration's setup sheet, open over its page. */
async function openSetup(app, id) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await sleep(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await sleep(300);
}

/** Google Cloud's or Firebase's sheet as a member who presses Connect sees it: one way in, its button ready. */
async function openSheet(app, id) {
  await openSetup(app, id);
  assert.equal(await app.run(`document.querySelectorAll('.u-sheet button[data-detail-key^=via-], .u-sheet [data-k=provider]').length`), 0, "one way in: nothing to pick");
  assert.doesNotMatch(await words(app), /How to connect|[Ss]ervice account|Default project/, "a Google account alone, with no key and no default project");
  assert.ok(await until(async () => (await buttons(app)).some((b) => b.t === "Continue in browser")), `its primary: ${await words(app)}`);
}

/** Continue in browser, to the field that takes the code. */
async function toField(app, id) {
  const before = (await app.run("globalThis.__pasteOpened.length")) ?? 0;
  assert.ok(await press(app, /^Continue in browser$|^Try again$/));
  assert.ok(await until(() => app.run(`!!document.querySelector(${J(FIELD)})`)), `the field comes: ${await words(app)}`);
  assert.deepEqual((await app.run("globalThis.__pasteOpened")).slice(before), [PAGES[id]], "its page opened once, by itself");
}

/** The integration connected already, with a profile "Servers" of its own, its page showing both. */
async function beside(app, id, more) {
  hub(app, "integration.connect", { integration_id: id, default_node: rows(app, "node").find((n) => !n.revoked && !n.sandbox)?.id });
  hub(app, "integration.profile_add", { integration_id: id, name: "Servers", ...more });
  assert.deepEqual(made(app, id), { connections: 1, profiles: 1 });
  // The sheet reads the rows once, as it opens: its page shows the profile first.
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
  await app.until(`(document.querySelector('.us-page')?.innerText ?? '').includes('Servers')`, 20_000);
}

const nothingLeft = async (app, id) => {
  assert.ok(await until(() => { const m = made(app, id); return m.connections === 0 && m.profiles === 0; }), `taken back: ${J(made(app, id))}`);
};

test("a hub that does not offer the sign-in lists neither Google Cloud nor Firebase", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t, { offered: false });
  try {
    const features = await said(app);
    assert.deepEqual([features.includes(TAKES), features.includes(OFFERED)], [true, false], "it knows the command, and does not offer the part");
    await nowhere(app);
  } finally {
    await app.close();
  }
});

test("a Stable hub lists both with nothing told, and one from before pasted codes neither", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    const features = await said(app);
    assert.deepEqual([features.includes(TAKES), features.includes(OFFERED)], [true, true]);
    assert.deepEqual(features.filter((f) => f.startsWith("feat:")), saidAt("Stable"), "what a Stable hub offers, and no more");
    assert.deepEqual(await listed(app, ["gcp", "firebase"]), ["gcp", "firebase"]);
    await app.run(`(sessionStorage.setItem(${J(OLD_HUB)}, "1"), true)`);
    await app.send("Page.reload", {});
    await sleep(300);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__pasteSent)", 30_000);
    assert.equal((await said(app)).includes(TAKES), false);
    await nowhere(app);
  } finally {
    await app.close();
  }
});

test("a sign-in its machine could not finish says why, and never blames the code", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    await openSheet(app, "gcp");
    await toField(app, "gcp");
    await paste(app, OFFLINE);
    assert.ok(await press(app, /^Finish$/));
    assert.ok(await until(async () => (await words(app)).includes(OFFLINE_SAYS)), await words(app));
    assert.doesNotMatch(await words(app), /That code did not work|exit code/);
    await nothingLeft(app, "gcp");
  } finally {
    await app.close();
  }
});

test("Google Cloud: the pasted code goes once to the waiting program, and the profile is connected", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    await openSheet(app, "gcp");
    await toField(app, "gcp");
    assert.match(await words(app), /Waiting for code\s+accounts\.google\.com/);
    assert.doesNotMatch(await words(app), /Session ID/, "Google Cloud names no session");
    assert.deepEqual((await buttons(app)).map((b) => b.t).sort(), ["Finish", "Stop waiting"], "Stop waiting stands in for Cancel");
    assert.ok((await buttons(app)).find((b) => b.t === "Finish").off, "nothing to finish with yet");
    // The field takes the focus in the frame that first draws it (SetupKinds.tsx), and headless Chrome's next frame can
    // come over a second after the field is in the page: waited for here, and still asserted below.
    await until(() => app.run(`document.activeElement === document.querySelector(${J(FIELD)})`));
    const box = await app.run(`(() => { const f = document.querySelector(${J(FIELD)}); const s = getComputedStyle(f); return { focus: document.activeElement === f, off: f.autocomplete, spell: f.getAttribute('spellcheck'), border: s.borderTopWidth, radius: parseFloat(s.borderTopLeftRadius) }; })()`);
    assert.deepEqual([box.focus, box.off, box.spell, box.border], [true, "off", "false", "0px"], J(box));
    assert.ok(box.radius >= 16, `a pill: ${box.radius}`);

    assert.ok(await press(app, /^Open the page again$/));
    assert.equal((await app.run("globalThis.__pasteOpened")).length, 2, "again, only when asked");

    // Not a code: said at the field, and nothing sent.
    await paste(app, "two words");
    assert.ok(await press(app, /^Finish$/));
    assert.ok(await until(async () => /no spaces/.test(await words(app))));
    assert.equal((await sent(app, "integration.owner_step_input")).length, 0);

    // Refused before the program had it: the field is back, for another paste.
    await app.run(`(globalThis.__pasteRefuse = "the machine is busy: try again", true)`);
    await paste(app, GOOD);
    assert.ok(await press(app, /^Finish$/));
    assert.ok(await until(async () => /The machine is busy/.test(await words(app))), await words(app));
    assert.equal(await app.run(`document.querySelector(${J(FIELD)}).value`), "", "the code sent is not kept in the field");

    await paste(app, `  ${GOOD} `);
    await key(app, "Enter", 13);
    assert.ok(await until(async () => /Profile name/.test(await words(app))), `connected: ${await words(app)}`);
    assert.match(await words(app), /^Connected$/m, "no account came back: said to be connected, never as the product");
    const inputs = await sent(app, "integration.owner_step_input");
    assert.deepEqual([inputs.length, inputs[1].code, inputs[1].session_id], [2, GOOD, inputs[0].session_id], "trimmed, to the same session");
    assert.equal((await sent(app, "integration.owner_step")).length, 0, "no second step");
    assert.equal(await app.run(`document.documentElement.outerHTML.includes(${J(GOOD)})`), false, "the code is nowhere on the page");
    assert.deepEqual(made(app, "gcp"), { connections: 1, profiles: 1 });
    assert.equal(rows(app, "integration_profile").find((p) => p.integration_id === "gcp").provider ?? null, null, "one way in, named by no provider");
  } finally {
    await app.close();
  }
});

test("Firebase: its session ID shows beside the field, and its second step takes the code", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    await openSheet(app, "firebase");
    await toField(app, "firebase");
    const text = await words(app);
    assert.match(text, /Waiting for code\s+auth\.firebase\.tools/);
    assert.ok(text.includes("Session ID") && text.includes(SESSION), text);
    assert.ok(await app.run(`!!document.querySelector('.u-sheet .um-int-session button[aria-label="Copy session ID"]')`));
    await sleep(700);
    assert.ok(await app.run(`!!document.querySelector(${J(FIELD)})`), "its first step has ended, and the sheet still waits for the code");
    await paste(app, GOOD);
    assert.ok(await press(app, /^Finish$/));
    assert.ok(await until(async () => /Checking code/.test(await words(app))), await words(app));
    assert.ok(await until(async () => /Profile name/.test(await words(app))), `connected: ${await words(app)}`);
    assert.match(await words(app), /^Connected$/m, "no account came back: said to be connected, never as the product");
    const [args] = await sent(app, "integration.owner_step");
    const profile = rows(app, "integration_profile").find((p) => p.integration_id === "firebase");
    assert.deepEqual([args.step, args.code, args.provider, args.profile_id], ["login_complete", GOOD, undefined, profile.id]);
    assert.equal((await sent(app, "integration.owner_step_input")).length, 0);
  } finally {
    await app.close();
  }
});

test("a second Google account signs in beside the first, on the one connection", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    for (const id of ["gcp", "firebase"]) {
      await beside(app, id, {});
      await openSheet(app, id);
      assert.match(await words(app), /^New .+ profile$/m, "a second profile's sheet");
      await toField(app, id);
      await paste(app, GOOD);
      assert.ok(await press(app, /^Finish$/));
      assert.ok(await until(async () => /Profile name/.test(await words(app))), `${id}: ${await words(app)}`);
      assert.deepEqual(made(app, id), { connections: 1, profiles: 2 }, id);
      await sleep(600); // past the other half of a double press
      assert.ok(await press(app, /^Done$/));
      assert.ok(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`))), `${id}: closed`);
    }
  } finally {
    await app.close();
  }
});

test("a new profile of an integration with two ways in still picks either", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await world(t);
  try {
    await beside(app, "gitlab", { provider: "token" });
    await openSetup(app, "gitlab");
    assert.match(await words(app), /^New .+ profile$/m, "a second profile's sheet");
    assert.deepEqual(await waysIn(app), [["Browser sign-in", true], ["Access token", false]]);
    assert.ok(await press(app, /^Access token$/), "the control is live, not the way in words");
    assert.ok(await until(async () => /Personal access token/.test(await words(app))), await words(app));
    assert.deepEqual(await waysIn(app), [["Browser sign-in", false], ["Access token", true]]);
    assert.ok(await press(app, /^Browser sign-in$/));
    assert.ok(await until(async () => !/Personal access token/.test(await words(app))), await words(app));
    assert.deepEqual(await waysIn(app), [["Browser sign-in", true], ["Access token", false]]);
    await key(app, "Escape", 27);
    assert.ok(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`))), "closed");
    assert.deepEqual(made(app, "gitlab"), { connections: 1, profiles: 1 }, "looking made nothing");
  } finally {
    await app.close();
  }
});

test("a code that does not work, Stop waiting and Escape leave nothing behind, and Try again starts clean", { skip: why || false, timeout: 240_000 }, async (t) => {
  const app = await world(t);
  try {
    for (const id of ["gcp", "firebase"]) {
      await openSheet(app, id);
      await toField(app, id);
      assert.deepEqual(made(app, id), { connections: 1, profiles: 1 }, `${id}: made for the sign-in under way`);
      await paste(app, "4/wrong");
      assert.ok(await press(app, /^Finish$/));
      assert.ok(await until(async () => /That code did not work\. Try again for a new one/.test(await words(app))), `${id}: ${await words(app)}`);
      assert.doesNotMatch(await words(app), /exit code|Login failed/, "in plain words");
      assert.equal(await app.run(`!!document.querySelector(${J(FIELD)})`), false, "a spent code's field is gone");
      await nothingLeft(app, id);

      await toField(app, id);
      assert.equal(await app.run(`document.querySelector(${J(FIELD)}).value`), "");
      await sleep(600); // past the other half of a double press
      assert.ok(await press(app, /^Stop waiting$/));
      assert.ok(await until(async () => (await buttons(app)).some((b) => b.t === "Continue in browser")), `${id}: ${await words(app)}`);
      assert.equal(await app.run(`!!document.querySelector(${J(FIELD)})`), false);
      await nothingLeft(app, id);
      if (id === "gcp") assert.ok((await sent(app, "integration.owner_step_cancel")).length >= 1, "ended on the machine");

      await toField(app, id);
      await paste(app, GOOD);
      await key(app, "Escape", 27);
      assert.ok(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`))), `${id}: closed`);
      await nothingLeft(app, id);
    }
    const codes = [...(await sent(app, "integration.owner_step_input")), ...(await sent(app, "integration.owner_step"))].map((a) => a.code);
    assert.deepEqual(codes, ["4/wrong", "4/wrong"], "a code typed and never finished is never sent");
  } finally {
    await app.close();
  }
});
