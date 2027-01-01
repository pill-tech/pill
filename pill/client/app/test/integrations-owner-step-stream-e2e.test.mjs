// §15.3, a live sign-in, end to end against a real hub and a real `pill-node` (integrations-live-node.mjs): the sheet
// opened from a profile's "Sign in again" (Settings → Integrations → the profile) runs the owner's `login` on the
// machine as a live session, so
//
// - a device code (GitHub) shows while the step still waits, before it ends, with its page, "Copy code" and its time;
// - a QR (WhatsApp) shows while the step waits and is drawn again in place when the machine draws a new one;
// - "Stop waiting" ends the step on the machine: its whole process group, the child it started too;
// - approved on the vendor's side, the step ends, the profile's check passes on the machine, and the sheet closes.
//
// Nothing between the page and the machine is stood in for: the page's commands go to the real hub, which orders the
// real node, which runs the stand-in program as it would the vendor's CLI. A spy only notes what the page sent.
//
//   CHROME=… node --test test/integrations-owner-step-stream-e2e.test.mjs   (release pill-hub, pill-node, stand-in node)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { SPY, alive, cmd, liveNode, missing, pidOf, rows, seedSignedOut, sleep } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const why = missing();
const step = (what) => console.log(`step: ${what}`);
const SHEET = `document.querySelector('.u-sheet')`;
const sheetText = (app) => app.run(`${SHEET}?.innerText ?? ''`);
const sent = (app) => app.run("globalThis.__osSent ?? []");
const until = async (ok, ms = 20_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};

/** Presses the last visible, enabled button in `scope` whose words match, as a mouse does. */
async function press(app, scope, words) {
  const at = await app.run(`(() => {
    const re = new RegExp(${J(words.source)}, ${J(words.flags)});
    const all = [...document.querySelectorAll(${J(`${scope} button, ${scope} a[role=button]`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true');
    const b = all.filter((b) => re.test((b.textContent || '').trim()) || re.test(b.getAttribute('aria-label') || '')).at(-1);
    if (!b) return null;
    b.scrollIntoView({ block: 'center' });
    const r = b.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  if (!at) return false;
  await sleep(120);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}

/** The profile's page, then its "Sign in again": the sheet open on it. */
async function signInAgain(app, integration, slug) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration, slug] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  assert.ok(await until(() => press(app, ".us-page", /^Sign in again$/)), `${integration}'s profile offers Sign in again: ${await app.run("document.querySelector('.us-page')?.innerText ?? ''")}`);
  await app.until(`!!${SHEET}`, 10_000);
  await sleep(300);
}

/**
 * After "Stop waiting" (Review 1 P1-2 / V-1): no QR is left drawn over the idle sheet, it says it stopped, and it
 * offers a new one with Cancel.
 */
async function stoppedClean(app) {
  assert.ok(await until(async () => /Show a QR code/.test(await sheetText(app)), 10_000), `ready again: ${await sheetText(app)}`);
  assert.equal(await app.run(`document.querySelectorAll('.u-sheet .um-int-qr, .u-sheet .um-int-qr svg').length`), 0, "no QR left drawn");
  const text = await sheetText(app);
  assert.match(text, /Stopped waiting\./, "said plainly");
  assert.match(text, /Cancel/);
  assert.doesNotMatch(text, /Waiting for scan|Generating QR code|Linked Devices/);
}

/** Opens the app with the spy, a real node, and both profiles found signed out by the node's own check. */
async function world(app) {
  const node = await liveNode(app);
  const made = seedSignedOut(app.hub, node.id);
  for (const [integration, id] of Object.entries(made)) {
    const p = rows(app.hub, "integration_profile").find((r) => r.id === id);
    assert.equal(p?.auth_state, "expired", `${integration}: the machine's check found it signed out: ${J(p)}`);
  }
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SPY });
  await app.send("Page.reload", {});
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__osSent)", 30_000);
  return { node, made };
}

test("a device code shows while the step waits; Stop waiting ends its whole group on the machine; approved, it signs in", { skip: why || false, timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  let node;
  try {
    ({ node } = await world(app));
    step("GitHub: Sign in again, then Get a code");
    await signInAgain(app, "github", "work");
    assert.ok(await press(app, ".u-sheet", /^Get a code$/), `the sheet's primary gets a code: ${await sheetText(app)}`);

    step("the code, live, while the step still waits on the machine");
    assert.ok(await until(async () => (await sheetText(app)).includes("E2E7-C0DE")), `the code shows: ${await sheetText(app)}\n${node.log().slice(-1500)}`);
    const live = await sheetText(app);
    // Once the code is shown, the wait is said once, on the line of the code's clock, and the foot holds its buttons alone.
    assert.match(live, /Waiting for GitHub\.\s+Expires in/, "still waiting: the step has not ended");
    assert.equal((live.match(/Waiting/g) ?? []).length, 1, "said once");
    assert.match(live, /Copy code/);
    assert.match(live, /github\.com\/login\/device/, "where to enter it, whole: it is typed on another device");
    assert.match(live, /Expires in 1[45]:\d\d/, "its time, as the step said it");
    assert.equal(await app.run(`[...document.querySelectorAll('.u-sheet .u-sheet-f button')].map((b) => b.textContent.trim()).filter((t) => t === 'Cancel').length`), 0, "Stop waiting stands in for Cancel while it waits");
    assert.ok(await app.run(`!!document.querySelector('.u-sheet a.um-int-link[href^="https://github.com/"]')`), "the page to enter it on is a link");
    const [gh, child] = [pidOf(node.dir, "gh.pid"), pidOf(node.dir, "gh-child.pid")];
    assert.ok(alive(gh) && alive(child), "the step and its child run on the machine");
    const list = await sent(app);
    const start = list.find((s) => s.name === "integration.owner_step_start");
    assert.ok(start, `a live session was started: ${J(list.map((s) => s.name))}`);
    assert.equal(start.args.step, "login");
    assert.ok(list.some((s) => s.name === "integration.owner_step_poll"), "and polled");
    assert.ok(!list.some((s) => s.name === "integration.owner_step"), "never the one-shot step");

    step("Stop waiting: the whole group ended on the machine");
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, ".u-sheet", /^Stop waiting$/), "Stop waiting while the code shows");
    const cancel = await until(async () => (await sent(app)).find((s) => s.name === "integration.owner_step_cancel"), 10_000);
    assert.ok(cancel, "the session is called off");
    assert.ok(await until(() => !alive(gh) && !alive(child), 10_000), `the step (${gh}) and its child (${child}) are gone`);
    assert.ok(await until(async () => /Get a code/.test(await sheetText(app))), "the sheet is ready to try again");

    step("again, then turned down on GitHub's page: said plainly, never the program's exit code");
    assert.ok(await press(app, ".u-sheet", /^Get a code$/));
    assert.ok(await until(async () => (await sheetText(app)).includes("E2E7-C0DE")), "a code");
    node.approve("decline");
    assert.ok(await until(async () => /Try again/.test(await sheetText(app))), `it offers another try: ${await sheetText(app)}`);
    const declined = await sheetText(app);
    assert.match(declined, /The sign-in was not approved\./);
    assert.doesNotMatch(declined, /exit code|E2E7-C0DE|Copy code/);

    step("again, then approved: the step ends, the check passes on the machine, the sheet closes");
    assert.ok(await press(app, ".u-sheet", /^Try again$/));
    assert.ok(await until(async () => (await sheetText(app)).includes("E2E7-C0DE")), "a code again");
    const again = pidOf(node.dir, "gh.pid");
    assert.notEqual(again, gh, "a new run");
    node.approve();
    assert.ok(await until(async () => !(await app.run(`!!${SHEET}`)), 30_000), `the sheet closes once signed in: ${await sheetText(app)}`);
    assert.match(await app.run("document.body.innerText"), /signed in again/i, "said in a toast");
    assert.ok(await until(() => rows(app.hub, "integration_profile").find((p) => p.integration_id === "github")?.auth_state === "ok", 15_000), "the profile's check passed on the machine");
    assert.ok(!alive(again), "the step ended by itself");
  } finally {
    await node?.stop();
    await app.close();
  }
});

test("a QR shows while the step waits and is drawn again in place when the machine draws a new one; Stop waiting ends it", { skip: why || false, timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  let node;
  try {
    ({ node } = await world(app));
    step("WhatsApp: Sign in again, then Show a QR code");
    await signInAgain(app, "wacli", "phone");
    assert.ok(await press(app, ".u-sheet", /^Show a QR code$/), `the sheet's primary shows a QR: ${await sheetText(app)}`);
    const plate = () => app.run(`document.querySelector('.u-sheet .um-int-qr')?.innerHTML ?? ''`);
    const first = await until(plate, 20_000);
    assert.ok(first.includes("<svg"), `a QR is drawn while the step waits: ${await sheetText(app)}\n${node.log().slice(-1500)}`);
    assert.match(await sheetText(app), /Waiting for scan/, "still waiting, for the phone now");
    const second = await until(async () => {
      const now = await plate();
      return now && now !== first ? now : null;
    }, 20_000);
    assert.ok(second, "the new QR replaced the first in place");
    assert.equal(await app.run(`document.querySelectorAll('.u-sheet .um-int-qr').length`), 1, "one plate, drawn again");
    const pid = pidOf(node.dir, "wacli.pid");
    assert.ok(alive(pid));
    step("Stop waiting");
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, ".u-sheet", /^Stop waiting$/), "Stop waiting while the QR shows");
    assert.ok(await until(async () => (await sent(app)).some((s) => s.name === "integration.owner_step_cancel"), 10_000));
    assert.ok(await until(() => !alive(pid), 10_000), "the step is gone from the machine");
    await stoppedClean(app);
    // Approved after a new start: it links, and the sheet closes.
    assert.ok(await press(app, ".u-sheet", /^Show a QR code$/));
    assert.ok(await until(async () => (await plate()).includes("<svg"), 20_000));
    node.approve("approve-qr");
    assert.ok(await until(async () => !(await app.run(`!!${SHEET}`)), 30_000), `the sheet closes once linked: ${await sheetText(app)}`);
  } finally {
    await node?.stop();
    await app.close();
  }
});

/** `__pill.integrations.openSetup` for a new profile on the live node: the sheet open on its first half. */
async function firstLink(app, node) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["wacli"] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: "wacli", node })}), true)`);
  await app.until(`!!${SHEET}`, 10_000);
  await sleep(300);
}

// itm_01MA7KBN3MNKNZXSTJW38FBPSA: a first link's profile starts unchecked (never "Connected" while the sheet waits),
// "Stop waiting" takes it back (no row left behind the idle sheet), and a link that finishes is signed in only once
// the machine's check of it passed (wacli's `--json auth status` held to `data.authenticated`).
test("a first WhatsApp link is unchecked while it waits, leaves nothing behind when stopped, and is signed in once its check passes", { skip: why || false, timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  let node;
  try {
    let seeded;
    ({ node, made: seeded } = await world(app));
    const wacli = () => rows(app.hub, "integration_profile").filter((r) => r.integration_id === "wacli");
    // A first link: the profile the world signed out is removed, so the connection has none.
    cmd(app.hub, "integration.profile_remove", { profile: seeded.wacli });
    assert.ok(await until(() => wacli().length === 0, 10_000), `no WhatsApp profile left: ${J(wacli())}`);
    const before = [];
    const seen = async (what) => {
      if (!process.env.E2E_SHOTS) return;
      const g = await app.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(process.env.E2E_SHOTS, `e2e-first-link-${what}.png`), Buffer.from(g.data, "base64"));
    };
    step("WhatsApp: a new profile, then Show a QR code");
    await firstLink(app, node.id);
    const titleNow = () => app.run(`document.querySelector('.u-sheet h2')?.textContent?.trim() ?? ''`);
    const titled = await titleNow();
    assert.equal(titled, "Connect WhatsApp", "a first link's title");
    assert.ok(await press(app, ".u-sheet", /^Show a QR code$/), `the sheet's primary shows a QR: ${await sheetText(app)}`);
    const plate = () => app.run(`document.querySelector('.u-sheet .um-int-qr')?.innerHTML ?? ''`);
    const drawn = await until(async () => (await plate()).includes("<svg"), 20_000);
    await seen(drawn ? "qr" : "no-qr");
    assert.ok(drawn, `the universal-link QR is drawn: ${await sheetText(app)}\n${await app.run(`document.querySelector('.u-sheet')?.outerHTML?.slice(0, 3000) ?? ''`)}\n${node.log().slice(-1500)}`);
    const made = await until(() => wacli().find((r) => !before.includes(r.id)), 10_000);
    assert.ok(made, "the sheet made its profile");
    assert.equal(made.auth_state, "unchecked", `never signed in while it waits: ${J(made)}`);
    assert.equal(await titleNow(), titled, "the title holds while the sheet's own profile waits (Step 4c)");
    step("Stop waiting: the new profile is taken back");
    const firstPid = pidOf(node.dir, "wacli.pid");
    assert.ok(firstPid, "the stand-in runs the step, never a program the install fetched");
    await sleep(600); // past the other half of a double press
    assert.ok(await press(app, ".u-sheet", /^Stop waiting$/), "Stop waiting while the QR shows");
    assert.ok(await until(() => !alive(firstPid), 10_000), `the first step (${firstPid}) is gone from the machine`);
    assert.ok(await until(() => !wacli().some((r) => r.id === made.id), 15_000), `nothing left behind: ${J(wacli())}`);
    await stoppedClean(app);
    assert.equal(await titleNow(), titled, "and after Stop waiting");
    step("Again, and linked: signed in once the check passed");
    assert.ok(await press(app, ".u-sheet", /^Show a QR code$/));
    assert.ok(await until(async () => (await plate()).includes("<svg"), 20_000));
    node.approve("approve-qr");
    const linked = await until(() => wacli().find((r) => !before.includes(r.id) && r.auth_state === "ok"), 30_000);
    if (!linked) await seen("not-linked");
    const has = (f) => existsSync(join(node.dir, f));
    assert.ok(linked, `signed in once its check passed: ${J(wacli())}\n${await sheetText(app)}\nstand-in ran: ${pidOf(node.dir, "wacli.pid")}, approved: ${!has("approve-qr")}, linked: ${has("wacli-authed")}\n${node.log().slice(-1500)}`);
  } finally {
    await node?.stop();
    await app.close();
  }
});

