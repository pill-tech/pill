// A tool's first install, as each way in says it: uv took 83s to put Telegram's tool on
// a Mac while its sheet said "Getting a code…" over "Scan with Telegram on your phone". Read off every state the sheet
// was drawn in (`RECORD`), on a real hub, for each kind:
//
// - a slow install says "Setting up <tool>" and what to expect, and nothing the sign-in says until the tool is there:
//   no code on its way, no QR's place, no page to approve, no test;
// - one that answers at once (the tool is there already) never flashes "may take a few minutes";
// - Stop waiting, or Cancel, is there to press all along, and leaves nothing on the hub, nor on the sheet once the
//   install it left behind answers;
// - no machine is said to hold a code back while it is still installing (45s and more).
//
// Telegram's own runs on a real `pill-node` (integrations-telegram-live.mjs), its answer to the install held.
//
//   CHROME=… node --test test/integrations-setup-wait-e2e.test.mjs   (release pill-hub, pill-node, stand-in node; python3)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { missing } from "./integrations-live-node.mjs";
import { CODE, PHONE, field, offerInAppLogin, openSheet, press as pressIn, sheetText, telegramNode, type, until } from "./integrations-telegram-live.mjs";
import { HOLD, KINDS, MINUTES, RECORD, TOO_SOON, button, closeSheet, fill, left, load, openKind, press, sleep, standIn, telegramSheet, unseed, waitAt, words } from "./integrations-setup-wait-lib.mjs";

const why = missing();
const J = JSON.stringify;
const SLOW = 2400;
const seen = (app) => app.run("globalThis.__seen");
const hold = (app, ms) => app.run(`(globalThis.__wbHold = { "integration.install": ${ms}, "integration.owner_step": 700, "integration.profile_test": 700, "integration.profile_secret_import": 700 }, globalThis.__seen.length = 0, globalThis.__wbSent.length = 0, true)`);
/** When the page sent the install under way. */
const sentAt = async (app) => {
  const at = await until(() => app.run(`globalThis.__wbSent.find((s) => s.name === "integration.install")?.at ?? 0`), 10_000);
  assert.ok(at, `the tool is asked for: ${await words(app)}`);
  return at;
};

/** `t`, the test it is for: one timed out takes the app down with it. */
async function world(t) {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  const studio = await standIn(app);
  await load(app);
  await load(app);
  return { app, studio };
}

test("every kind: a slow first install says it is setting up, and nothing of the sign-in until the tool is there", { skip: why || false, timeout: 600_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    for (const k of KINDS)
      await t.test(`${k.kind} (${k.id})`, async () => {
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        await hold(app, SLOW);
        await press(app, k.press);
        const at = await sentAt(app);
        await sleep(Math.max(0, at + 1300 - (await app.run("Date.now()"))));
        assert.ok(await button(app, k.stops ? /^Stop waiting$/ : /^(Cancel|Back)$/), `it can be left while it installs: ${await words(app)}`);
        assert.equal(await app.run(`document.querySelectorAll('.u-setup').length`), 1, `said once: ${await words(app)}`);
        // The tool is there: what comes next is the sign-in's own.
        if (k.missing) await app.run(`(globalThis.__wbFail = {}, true)`);
        await until(async () => !(await app.run(`!!document.querySelector('.u-setup')`)), 10_000);
        await sleep(900);
        const all = await seen(app);
        const during = all.filter((s) => s.text !== null && s.t >= at && s.t < at + SLOW - 60);
        for (const s of during) assert.doesNotMatch(s.text, TOO_SOON, `said at ${s.t - at}ms of an install`);
        for (const s of during.filter((s) => s.t < at + 600)) assert.ok(!s.setup && !MINUTES.test(s.text), `not slow yet at ${s.t - at}ms: ${s.text}`);
        const slow = during.filter((s) => s.setup);
        assert.ok(slow.length, `it says it is setting up: ${J(during)}`);
        for (const s of slow) {
          assert.equal(s.title, `Setting up ${k.name}`);
          assert.match(s.text, /First-time setup on .+ may take a few minutes\./);
          assert.equal(s.plate, false, "nothing that looks like a code to scan");
        }
        // A QR's stage: one size from the press, through a slow setup, to the code's own place. Nothing jumps.
        if (k.id === "wacli") {
          const tall = all.filter((s) => s.t >= at && (s.plate || s.setup));
          assert.ok(tall.some((s) => s.plate) && tall.some((s) => s.setup), J(tall));
          assert.equal(new Set(tall.map((s) => s.tall)).size, 1, `the sheet keeps its size: ${J(tall.map((s) => [s.t - at, s.tall]))}`);
        }
        if (k.next) {
          const after = all.filter((s) => s.t >= at + SLOW - 60 && !s.setup && s.text !== null);
          assert.ok(after.some((s) => k.next.test(s.text)), `then the sign-in's own words (${k.next}): ${J(after.map((s) => s.text.slice(0, 240)))}`);
        }
        await closeSheet(app);
      });
  } finally {
    await app.close();
  }
});

test("every kind: a tool that is there already never flashes that it may take minutes", { skip: why || false, timeout: 600_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    for (const k of KINDS)
      await t.test(`${k.kind} (${k.id})`, async () => {
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        await hold(app, 300);
        await press(app, k.press);
        const at = await sentAt(app);
        if (k.missing) await app.run(`(globalThis.__wbFail = {}, true)`);
        await sleep(2200);
        const all = (await seen(app)).filter((s) => s.text !== null && s.t >= at);
        for (const s of all) assert.ok(!s.setup && !MINUTES.test(s.text), `at ${s.t - at}ms: ${s.text}`);
        for (const s of all.filter((s) => s.t < at + 240)) assert.doesNotMatch(s.text, TOO_SOON, `said at ${s.t - at}ms of an install`);
        await closeSheet(app);
      });
  } finally {
    await app.close();
  }
});

test("Stop waiting and Cancel leave nothing behind, and an install left behind says nothing when it answers", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    for (const k of KINDS.filter((k) => ["github", "wacli", "firebase", "zoho-cliq", "resend", "helm"].includes(k.id)))
      await t.test(`${k.kind} (${k.id})`, async () => {
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        await hold(app, SLOW);
        await press(app, k.press);
        await sentAt(app);
        await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
        await press(app, k.stops ? /^Stop waiting$/ : /^Cancel$/);
        if (k.stops) {
          await until(() => button(app, k.press), 5000);
          assert.equal(await app.run(`!!document.querySelector('.u-setup')`), false, "no longer setting up");
          // Tried again at once: the first install's answer, as it comes, is not the second's.
          // A secret typed for the first is let go as it begins, and typed again.
          await fill(app, k);
          await app.run(`(globalThis.__wbHold["integration.install"] = 4000, globalThis.__seen.length = 0, true)`);
          await press(app, k.press);
          await sleep(2600);
          assert.equal(await app.run(`!!document.querySelector('.u-setup')`), true, `the second is still on its way: ${await words(app)}`);
          await press(app, /^Stop waiting$/);
          await sleep(1800);
          assert.ok(await button(app, k.press), `idle, and it stays so: ${await words(app)}`);
          await closeSheet(app);
        } else {
          await sleep(SLOW);
          assert.equal(await app.run(`!!document.querySelector('.u-sheet')`), false, "closed");
        }
        assert.deepEqual(left(app.hub, k.id), [], "nothing left on the hub");
      });
  } finally {
    await app.close();
  }
});

test("under a form taller than its sheet, the wait is brought into view as it comes, and a member who scrolls away is left there", { skip: why || false, timeout: 120_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    // Contabo: a guide, two fields and two secrets over it, in a low window and on a phone.
    const k = { id: "contabo", press: /^Test and connect$/, name: "Contabo" };
    for (const [width, height] of [[1440, 600], [390, 844]])
      await t.test(`${width}x${height}`, async () => {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
        await load(app);
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        const BODY = `[...document.querySelectorAll('.u-sheet')].at(-1).querySelector('.u-sheet-b')`;
        assert.ok(await app.run(`${BODY}.scrollHeight > ${BODY}.clientHeight + 1`), "the form alone is taller than the sheet");
        await app.run(`(${BODY}.scrollTop = 0, true)`);
        await hold(app, 6000);
        await press(app, k.press);
        await sentAt(app);
        await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
        await sleep(300);
        const at = await waitAt(app);
        assert.ok(at?.scrolls && at.inView, `all of it is in view: ${J(at)}`);
        // The member goes back up to read the guide: nothing takes them down again.
        await app.run(`(${BODY}.scrollTop = 0, true)`);
        await sleep(1500);
        assert.equal((await waitAt(app)).top, 0, "left where they went");
        await press(app, /^Cancel$/);
        await sleep(500);
      });
  } finally {
    await app.close();
  }
});

test("45s into an install no machine is said to hold a code back: it says it is still installing", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    const k = KINDS.find((k) => k.id === "wacli");
    await openKind(app, k, studio.id);
    await hold(app, 48_000);
    await press(app, k.press);
    const at = await sentAt(app);
    await sleep(47_000);
    const during = (await seen(app)).filter((s) => s.t >= at);
    for (const s of during) assert.doesNotMatch(s.text, TOO_SOON, `said at ${s.t - at}ms`);
    assert.match(during.at(-1).text, /Still setting up WhatsApp First-time setup on/, "and it says it is still going");
    const slow = during.filter((s) => s.setup);
    assert.deepEqual([...new Set(slow.map((s) => s.title))], ["Setting up WhatsApp", "Still setting up WhatsApp"], "in place of what it said");
    assert.equal(new Set(slow.map((s) => s.tall)).size, 1, "and the sheet does not grow for it");
    assert.equal(await app.run(`[...document.querySelectorAll('.u-sheet p.u-sr[role="status"]')].some((e) => e.textContent === "Still setting up WhatsApp")`), true, "heard, too");
  } finally {
    await app.close();
  }
});

test("Telegram, on a real machine: no QR's place nor a scan while its tool installs, then the QR; a number the same", { skip: why || false, timeout: 300_000 }, async (t) => {
  offerInAppLogin();
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  let node;
  try {
    for (const source of [HOLD, RECORD]) await app.send("Page.addScriptToEvaluateOnNewDocument", { source });
    node = await telegramNode(app);
    await load(app);
    node.scenario({ qr: ["approve"], ttl: 30 });
    await telegramSheet(app, openSheet, { node: node.id });
    await app.run(`(__held.add("integration.install"), __seen.length = 0, true)`);
    assert.ok(await pressIn(app, /^Show a QR code$/));
    await until(() => app.run("__heldSent > 0"));
    const at = await app.run("Date.now()");
    await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
    await sleep(1500);
    let during = (await seen(app)).filter((s) => s.t >= at);
    for (const s of during) assert.doesNotMatch(s.text, TOO_SOON);
    assert.equal(during.at(-1).title, "Setting up Telegram");
    assert.equal(during.at(-1).plate, false, "no box where a QR would be");
    assert.ok(await button(app, /^Stop waiting$/));
    await app.run("__release()");
    assert.ok(await until(() => app.run(`!!document.querySelector('.um-int-qr svg')`), 60_000), `the QR: ${await sheetText(app)}\n${node.log().slice(-1500)}`);
    assert.match(await sheetText(app), /Scan with Telegram on your phone/);
    assert.ok(await pressIn(app, /^Stop waiting$/));
    await closeSheet(app);

    node.scenario({ phone: "15555550100", code: CODE });
    await telegramSheet(app, openSheet, { node: node.id });
    await pressIn(app, /^Phone & code$/);
    await type(app, "Phone number", PHONE);
    await app.run(`(__held.add("integration.install"), __seen.length = 0, true)`);
    assert.ok(await pressIn(app, /^Send code$/));
    await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
    await sleep(600);
    during = await seen(app);
    for (const s of during) assert.doesNotMatch(s.text, TOO_SOON);
    assert.equal(during.at(-1).title, "Setting up Telegram");
    await app.run("__release()");
    assert.ok(await until(() => field(app, "Code"), 60_000), `the code is asked for: ${await sheetText(app)}`);
    assert.equal(await app.run(`!!document.querySelector('.u-setup')`), false);
    await closeSheet(app);

  } finally {
    await node?.stop();
    await app.close();
  }
});

test("a harness's Install says it is setting up from the press until the hub answers", { skip: why || false, timeout: 120_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, plugins: true, signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
    await load(app, "ink", "settings/models");
    const ROWS = "[...document.querySelectorAll('.us-page .u-set-install')]";
    await app.until(`${ROWS}.length > 0`, 20_000);
    await sleep(1500);
    const name = await app.run(`${ROWS}[0].querySelector('.u-row-n').textContent`);
    const ROW = `${ROWS}.find((r) => r.querySelector('.u-row-n').textContent === ${J(name)})`;
    await app.run(`(__unsent.add("harness.add"), ${ROW}.querySelector('.u-btn').click(), true)`);
    assert.ok(await until(() => app.run(`${ROW}?.querySelector('.u-setup-in')?.textContent === 'Setting up'`), 5000), `${name}: ${await app.run(`${ROW}?.innerText ?? '(gone)'`)}, asked ${await app.run("__heldSent")}`);
    assert.equal(await app.run(`!!${ROW}.querySelector('.u-btn')`), false, "nothing to press again");
    await app.run("__release()");
    assert.ok(await until(() => app.run(`!${ROW}`), 20_000), "installed: a row of its own now, with no Install");
  } finally {
    await app.close();
  }
});
