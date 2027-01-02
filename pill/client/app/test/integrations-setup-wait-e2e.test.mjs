// A tool's first install, as each way in says it: uv took 83s to put Telegram's tool on
// a Mac while its sheet said "Getting a code…" over "Scan with Telegram on your phone". Read off every state the sheet
// was drawn in (`RECORD`), on a real hub, for each kind:
//
// - a slow install says "Setting up <tool>" and what to expect, and nothing the sign-in says until the tool is there:
//   no code on its way, no QR's place, no page to approve, no test;
// - one that answers at once (the tool is there already) never flashes "may take a few minutes";
// - Stop waiting, or Cancel, is there to press all along, and leaves nothing on the hub, nor on the sheet once the
//   install it left behind answers;
// - a double press on what begins it does not press Stop waiting, nor Cancel, which stands in its place by the second
//   half, even where the page is held up between the two and hears the second late; nor Done or Set access, where the
//   sign-in is through that soon; begun by Enter in a field, the same;
// - no machine is said to hold a code back while it is still installing (45s and more), nor by the try before it;
// - a wait stays the one it was as the page hears of the machines again (a heartbeat, a harness's update read again).
//
// Telegram's own runs on a real `pill-node` (integrations-telegram-live.mjs), its answer to the install held.
//
//   CHROME=… node --test test/integrations-setup-wait-e2e.test.mjs   (release pill-hub, pill-node, stand-in node; python3)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { liveNode, missing } from "./integrations-live-node.mjs";
import { CODE, PHONE, field, offerInAppLogin, openSheet, press as pressIn, sheetText, telegramNode, type, until } from "./integrations-telegram-live.mjs";
import { BEAT, HOLD, KINDS, LIVE, MINUTES, RECORD, SHORT, TOO_SOON, button, closeSheet, enterThenNext, fill, left, load, openKind, press, pressThenNext, pressTwice, pressTwiceHeldUp, rows, sleep, standIn, telegramSheet, unseed, waitAt, words } from "./integrations-setup-wait-lib.mjs";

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
async function world(t, more) {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  const studio = await standIn(app, more);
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
        // Looked for until the install is nearly over: a busy machine draws it later than the 650ms it is due at.
        await until(() => app.run(`!!document.querySelector('.u-setup')`), Math.max(0, at + SLOW - 200 - (await app.run("Date.now()"))));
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
          assert.match(s.text, /This may take a few minutes on .+\./);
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

/** A double press on `re` begins the sign-in and leaves it going; Stop waiting, pressed by itself after, ends it. */
async function begunByTwo(app, re) {
  const on = await pressTwice(app, re);
  await sleep(600);
  assert.ok(await button(app, /^Stop waiting$/), `still going, the second half on "${on}": ${await words(app)}`);
  await press(app, /^Stop waiting$/);
  assert.ok(await until(() => button(app, re), 5000), `stopped: ${await words(app)}`);
  return on;
}

test("a double press on what begins a sign-in leaves it going, and Stop waiting still ends it", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    const landed = new Set();
    for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]])
      for (const k of KINDS.filter((k) => ["firebase", "github", "wacli"].includes(k.id)))
        await t.test(`${k.kind} (${k.id}), ${width}x${height}`, async () => {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
          unseed(app.hub, k.id);
          await openKind(app, k, studio.id);
          await hold(app, 5000);
          const on = await begunByTwo(app, k.press);
          landed.add(on);
          t.diagnostic(`${k.id} ${width}x${height}: the second half on "${on}"`);
          await closeSheet(app);
        });
    // What the sheet's own guard is for. Telegram's, below, lands on Stop waiting too.
    assert.ok(landed.has("outside"), `one lands outside the sheet, shrunk from under it: ${J([...landed])}`);
  } finally {
    await app.close();
  }
});

/** Still going after a double press on what began it, whose second half was on `on`; then Cancel, by itself, closes it. */
async function goesOnThenCancels(app, k, on) {
  await sleep(600);
  assert.ok(await app.run(`!!document.querySelector('.u-sheet .u-setup')`), `still open and going, the second half on "${on}": ${await words(app)}`);
  await press(app, /^Cancel$/);
  assert.ok(await until(() => app.run(`!document.querySelector('.u-sheet')`), 5000), `Cancel closes it: ${await words(app)}`);
  await sleep(500);
  assert.deepEqual(left(app.hub, k.id), [], "nothing left on the hub");
}

test("a double press on what begins a tool's install, or a vault's sign-in, never presses the Cancel left in its place", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    const landed = new Set();
    for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]])
      for (const k of KINDS.filter((k) => ["helm", "bitwarden"].includes(k.id)))
        await t.test(`${k.kind} (${k.id}), ${width}x${height}`, async () => {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
          unseed(app.hub, k.id);
          await openKind(app, k, studio.id);
          await hold(app, 5000);
          const on = await pressTwice(app, k.press);
          landed.add(on);
          t.diagnostic(`${k.id} ${width}x${height}: the second half on "${on}"`);
          await goesOnThenCancels(app, k, on);
        });
    assert.ok(landed.has("Cancel"), `one lands on Cancel, moved to where the primary stood: ${J([...landed])}`);
  } finally {
    await app.close();
  }
});

test("a double press whose second half the page hears late, held up by the first, is a double press still", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    const landed = new Set();
    for (const [width, height] of [[1440, 900], [390, 844]])
      for (const k of KINDS.filter((k) => ["helm", "bitwarden", "github"].includes(k.id)))
        await t.test(`${k.kind} (${k.id}), ${width}x${height}`, async () => {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
          // A busy machine can stretch the 150ms past the 500 that make two presses one: such a try says nothing, and is made again.
          for (let n = 0; n < 6; n++) {
            unseed(app.hub, k.id);
            await openKind(app, k, studio.id);
            await hold(app, 5000);
            const { on, made, heard } = await pressTwiceHeldUp(app, k.press);
            t.diagnostic(`${k.id} ${width}x${height}: the second half on "${on}", made ${made}ms after the first, heard ${heard}ms after`);
            if (made >= 500) {
              await closeSheet(app);
              continue;
            }
            assert.ok(heard >= 500, `heard late: ${heard}ms`);
            landed.add(on);
            if (!k.stops) return await goesOnThenCancels(app, k, on);
            await sleep(600);
            assert.ok(await button(app, /^Stop waiting$/), `still going, the second half on "${on}": ${await words(app)}`);
            await press(app, /^Stop waiting$/);
            assert.ok(await until(() => button(app, k.press), 5000), `stopped: ${await words(app)}`);
            return await closeSheet(app);
          }
          assert.fail("this machine never pressed twice within 500ms");
        });
    assert.ok(landed.has("outside") && landed.has("Cancel"), `on Cancel, and outside the sheet: ${J([...landed])}`);
  } finally {
    await app.close();
  }
});

test("a second press within 500ms of the primary presses none of what came in its place: Cancel, Done or Set access", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  const byId = (id) => KINDS.find((k) => k.id === id);
  // A tool there already and a key that passes at once: the sheet is at its last step under the finger that began it.
  const atOnce = () => app.run(`(globalThis.__wbHold = { "integration.install": 0, "integration.profile_secret_set": 0, "integration.profile_test": 0 }, true)`);
  const cases = [
    { k: byId("helm"), next: /^Cancel$/, ready: () => hold(app, 5000) },
    { k: byId("resend"), next: /^Done$/, ready: atOnce },
    { k: byId("resend"), next: /^Set access$/, ready: atOnce },
  ];
  try {
    for (const [width, height] of [[390, 844], [1440, 900]])
      for (const { k, next, ready } of cases)
        // The same spot again, wherever it lands now; then what came in its place, wherever it stands.
        for (const there of [false, true])
          await t.test(`${k.id}, ${next.source}${there ? " itself" : ""}, ${width}x${height}`, async () => {
            await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
            for (let n = 0; n < 6; n++) {
              unseed(app.hub, k.id);
              await openKind(app, k, studio.id);
              await ready();
              const { on, made } = await pressThenNext(app, k.press, next, there);
              t.diagnostic(`${k.id} ${width}x${height}: the second press on "${on}", ${made}ms after the first`);
              // A busy machine can take longer than the 500 that make two presses one: such a try says nothing, and is made again.
              if (made >= 500) {
                await closeSheet(app);
                continue;
              }
              if (there) assert.match(on, next, "pressed itself");
              await sleep(600);
              assert.ok(await button(app, next), `still open, the second press on "${on}": ${await words(app)}`);
              await press(app, next);
              assert.ok(await until(() => app.run(`!document.querySelector('.u-sheet')`), 5000), `a press of its own closes it: ${await words(app)}`);
              unseed(app.hub, k.id);
              return;
            }
            assert.fail("this machine never pressed twice within 500ms");
          });
  } finally {
    await app.close();
  }
});

test("Enter in a field begins the sign-in as the primary does: a second press within 500ms leaves the last step open", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t);
  // Contabo: plain fields, where Enter begins it. Its tool is there and its keys pass at once.
  const k = { id: "contabo", press: /^Test and connect$/, name: "Contabo" };
  const next = /^Done$/;
  try {
    for (const [width, height] of [[390, 844], [1440, 900]])
      for (const there of [false, true])
        await t.test(`${there ? "Done itself" : "Enter again"}, ${width}x${height}`, async () => {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
          for (let n = 0; n < 6; n++) {
            unseed(app.hub, k.id);
            await openKind(app, k, studio.id);
            await app.run(`(globalThis.__wbHold = { "integration.install": 0, "integration.profile_secret_set": 0, "integration.profile_test": 0 }, true)`);
            // At a desktop the last step takes the focus to its name's field, whose Enter is "Done" too.
            const named = !there && width > 1000;
            const { on, made } = await enterThenNext(app, next, there, { named });
            t.diagnostic(`${width}x${height}: the second press on "${on}", ${made}ms after Enter`);
            // As over: a busy machine's slower try says nothing, and is made again.
            if (made >= 500) {
              await closeSheet(app);
              continue;
            }
            if (there) assert.match(on, next, "pressed itself");
            if (named) assert.equal(on, "a field", "pressed in the name's field");
            await sleep(600);
            assert.ok(await button(app, next), `still open, the second press on "${on}": ${await words(app)}`);
            await press(app, next);
            assert.ok(await until(() => app.run(`!document.querySelector('.u-sheet')`), 5000), `a press of its own closes it: ${await words(app)}`);
            unseed(app.hub, k.id);
            return;
          }
          assert.fail("this machine never pressed twice within 500ms");
        });
  } finally {
    await app.close();
  }
});

test("Telegram, on a real machine: a double press leaves its sign-in going, by QR and by a number put right", { skip: why || false, timeout: 300_000 }, async (t) => {
  offerInAppLogin();
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  let node;
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
    node = await telegramNode(app);
    await load(app);
    node.scenario({ phone: "15555550100", code: CODE, qr: ["hold"], ttl: 30 });
    await telegramSheet(app, openSheet, { node: node.id });
    await pressIn(app, /^QR code$/);
    await app.run(`(__held.add("integration.install"), true)`);
    const landed = [await begunByTwo(app, /^Show a QR code$/)];
    await app.run("(__release(), true)");

    await pressIn(app, /^Phone & code$/);
    await type(app, "Phone number", "+1 555 555 0199");
    await press(app, /^Send code$/);
    assert.ok(await until(async () => (await field(app, "Phone number"))?.bad, 60_000), `Telegram does not know it: ${await words(app)}\n${node.log().slice(-1500)}`);
    node.holdCode(true);
    await type(app, "Phone number", PHONE);
    landed.push(await begunByTwo(app, /^Send code$/));
    t.diagnostic(`telegram: the second half on ${J(landed)}`);
    assert.ok(landed.includes("Stop waiting"), `one lands on Stop waiting, moved to where it stood: ${J(landed)}`);
    await closeSheet(app);
  } finally {
    await node?.stop();
    await app.close();
  }
});

test("under a form taller than its sheet, the wait is brought into view as it comes, and a member who scrolls away is left there", { skip: why || false, timeout: 120_000 }, async (t) => {
  const { app, studio } = await world(t);
  try {
    // Contabo: two fields and two secrets over it, in a low window and on a phone.
    const k = { id: "contabo", press: /^Test and connect$/, name: "Contabo" };
    for (const [width, height] of [[1440, 600], [390, 844]])
      await t.test(`${width}x${height}`, async () => {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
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
    assert.match(during.at(-1).text, /Still setting up WhatsApp This may take a few minutes on/, "and it says it is still going");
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

test("Telegram's code late once its tool is there: said so after the wait, never while it installs, and gone as the code comes", { skip: why || false, timeout: 300_000 }, async (t) => {
  offerInAppLogin();
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  const NOTE = /Live studio may be slow to reach Telegram\. Keep waiting, or stop and try again\./;
  const hasNote = () => app.run(`!!document.querySelector('.u-sheet .um-int-tg .u-note')`);
  const noted = async (from) => (await seen(app)).filter((s) => s.t >= from && NOTE.test(s.text ?? ""));
  let node;
  try {
    for (const source of [HOLD, RECORD, SHORT]) await app.send("Page.addScriptToEvaluateOnNewDocument", { source });
    node = await telegramNode(app);
    await load(app);
    for (const [way, begin] of [["QR code", /^Show a QR code$/], ["Phone & code", /^Send code$/]])
      await t.test(way, async () => {
        node.scenario(way === "QR code" ? { qr: ["approve"], ttl: 30 } : { phone: "15555550100", code: CODE });
        await telegramSheet(app, openSheet, { node: node.id });
        await pressIn(app, way === "QR code" ? /^QR code$/ : /^Phone & code$/);
        if (way !== "QR code") await type(app, "Phone number", PHONE);
        await app.run(`(__long = 2000, __held.add("integration.install"), __held.add("integration.owner_step_start"), __heldSent = 0, __seen.length = 0, true)`);
        assert.ok(await pressIn(app, begin));
        await until(() => app.run("__heldSent > 0"));
        // The install outlasts the long wait: it says it is still setting up, and nothing of a code.
        await sleep(3200);
        assert.match(await words(app), /Still setting up Telegram/);
        for (const s of await seen(app)) assert.doesNotMatch(s.text ?? "", /slow to reach/);
        // The tool is there; the sign-in's own answer is held.
        await app.run(`(() => { __release(); __held.add("integration.owner_step_start"); return true; })()`);
        assert.ok(await until(() => app.run(`!document.querySelector('.u-setup')`), 10_000), await words(app));
        const from = await app.run("Date.now()");
        assert.ok(await until(hasNote, 15_000), `said once it is late: ${await words(app)}`);
        const late = (await seen(app)).find((s) => NOTE.test(s.text ?? ""));
        assert.ok(late && late.t - from > 1200, `${late?.t - from}ms from the sign-in's start: ${await words(app)}`);
        assert.doesNotMatch(late.text, /own screen/);
        assert.ok(await button(app, /^Stop waiting$/));
        await app.run("(__release(), true)");
        assert.ok(await until(() => (way === "QR code" ? app.run(`!!document.querySelector('.um-int-qr svg')`) : field(app, "Code")), 60_000), `the code's step: ${await words(app)}`);
        assert.equal(await hasNote(), false, "there is nothing late left to say");
        await pressIn(app, /^Stop waiting$/);
        await closeSheet(app);
      });

    /** The sheet by phone number, `number` handed over: the machine asks for it, and it is sent on. */
    const byNumber = async (number, long) => {
      await telegramSheet(app, openSheet, { node: node.id });
      await pressIn(app, /^Phone & code$/);
      await type(app, "Phone number", number);
      await app.run(`(__long = ${long}, __seen.length = 0, true)`);
      const sent = node.codesAsked();
      assert.ok(await pressIn(app, /^Send code$/));
      assert.ok(await until(() => node.codesAsked() > sent, 30_000), `the number is with Telegram: ${await words(app)}\n${node.log().slice(-1500)}`);
    };
    await t.test("the number handed over, and Telegram slow to send its code", async () => {
      node.scenario({ phone: "15555550100", code: CODE });
      node.holdCode(true);
      await byNumber(PHONE, 3000);
      assert.equal(await hasNote(), false, "not late yet");
      assert.ok(await until(hasNote, 10_000), `said once it is late: ${await words(app)}`);
      assert.match(await words(app), /Asking for a code/);
      assert.equal((await field(app, "Phone number"))?.disabled, true, "nothing asked of the member meanwhile");
      node.holdCode(false);
      assert.ok(await until(() => field(app, "Code"), 30_000), `the code is asked for: ${await words(app)}`);
      assert.equal(await hasNote(), false, "there is nothing late left to say");
      await pressIn(app, /^Stop waiting$/);
      await closeSheet(app);
    });
    await t.test("a number put right is waited on from the start again", async () => {
      node.scenario({ phone: "15555550100", code: CODE });
      await byNumber("+1 555 555 0199", 8000);
      const begun = await app.run("Date.now()");
      assert.ok(await until(async () => (await field(app, "Phone number"))?.bad, 30_000), `Telegram does not know it: ${await words(app)}`);
      node.holdCode(true);
      await sleep(2500);
      await type(app, "Phone number", PHONE);
      const from = await app.run("Date.now()");
      assert.ok(from - begun < 7000, "the first wait is not over, so its timer is still to come");
      assert.ok(await pressIn(app, /^Send code$/));
      assert.ok(await until(hasNote, 20_000), `said once this one is late: ${await words(app)}`);
      const [late] = await noted(begun);
      assert.ok(late.t - from >= 7900, `a whole wait of its own, not ${late.t - from}ms`);
      node.holdCode(false);
      assert.ok(await until(() => field(app, "Code"), 30_000), await words(app));
      await pressIn(app, /^Stop waiting$/);
      await closeSheet(app);
    });
    await t.test("late by phone number, then the QR instead: its own setup says nothing late", async () => {
      node.scenario({ phone: "15555550100", code: CODE, qr: ["approve"], ttl: 30 });
      node.holdCode(true);
      await byNumber(PHONE, 1500);
      assert.ok(await until(hasNote, 10_000), await words(app));
      await app.run(`(__held.add("integration.install"), __heldSent = 0, true)`);
      const from = await app.run("Date.now()");
      assert.ok(await pressIn(app, /^QR code$/));
      assert.ok(await until(() => app.run(`__heldSent > 0 && !!document.querySelector('.u-setup')`), 15_000), await words(app));
      await sleep(600);
      assert.equal(await hasNote(), false, await words(app));
      // The press itself is drawn after `from`: what is read is every state of the QR's own setup.
      for (const s of (await seen(app)).filter((s) => s.t >= from && s.setup)) assert.doesNotMatch(s.text, NOTE, `at ${s.t - from}ms`);
      await app.run("(__long = 0, __release(), true)");
      assert.ok(await until(() => app.run(`!!document.querySelector('.um-int-qr svg')`), 60_000), await words(app));
      await pressIn(app, /^Stop waiting$/);
      await closeSheet(app);
    });
  } finally {
    await node?.stop();
    await app.close();
  }
});

test("Runs on is held while Web Browser is added to the machine it shows: the member's again if that fails, that machine's once it is there", { skip: why || false, timeout: 120_000 }, async (t) => {
  const { app, studio } = await world(t);
  let mini;
  const ON = `document.querySelector('.u-sheet .um-int-setup-on [data-k="on"] select')`;
  const on = () => app.run(`(() => { const s = ${ON}; return s && { value: s.value, name: s.selectedOptions[0]?.textContent, disabled: s.disabled, chevron: !!s.parentElement.querySelector('.ic'), open: [...s.options].filter((o) => !o.disabled).length }; })()`);
  try {
    const k = KINDS.find((k) => k.id === "uber");
    // Another machine that could keep it: with one alone, Runs on is its name, and there is nothing to change.
    mini = await liveNode(app, { name: "Mac mini" });
    await load(app);
    unseed(app.hub, k.id);
    await openKind(app, k, studio.id);
    const before = await on();
    assert.ok(before && !before.disabled && before.chevron && before.open > 1, `another machine could be chosen: ${J(before)}`);
    const added = async () => {
      await hold(app, SLOW);
      await press(app, k.press);
      await sentAt(app);
      assert.ok(await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000), await words(app));
      const during = await on();
      assert.deepEqual([during?.value, during?.disabled, during?.chevron], [before.value, true, false], J(during));
      assert.ok((await app.run(`document.querySelector('.u-setup').textContent`)).replace(/\u00a0/g, " ").includes(before.name), `the wait names the same machine: ${await words(app)}`);
    };
    // Refused: nothing is there, so the machine is the member's to choose again.
    await app.run(`(globalThis.__wbFail["integration.install"] = "The download did not finish.", true)`);
    await added();
    assert.ok(await until(async () => (await on())?.disabled === false, 10_000), `free again: ${await words(app)}`);
    assert.equal((await on()).value, before.value, "and where it was");
    assert.ok(await button(app, k.press), `to be tried again: ${await words(app)}`);
    await app.run(`(delete globalThis.__wbFail["integration.install"], true)`);
    // Added: the sign-in's window opens where Web Browser is, so Runs on is that machine's name, with nothing to change.
    await added();
    assert.ok(await until(() => button(app, /^Open sign-in window$/), 10_000), await words(app));
    assert.equal(await on(), null, "no other machine to choose");
    assert.equal(await app.run(`document.querySelector('.u-sheet .um-int-setup-on [data-k="on"] .um-int-v')?.textContent`), before.name, "the machine it was added to");
    assert.equal(rows(app.hub, "integration_connection").find((c) => c.integration_id === "agent-browser")?.default_node_id, studio.id, "and connected there");
    await closeSheet(app);
  } finally {
    await mini?.stop();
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

test("a code late in one try is not said to be late in the next until that one's own sign-in has waited as long", { skip: why || false, timeout: 300_000 }, async (t) => {
  const { app, studio } = await world(t, [LIVE, SHORT]);
  const NOTE = /has not handed the code over/;
  const noted = () => until(async () => NOTE.test(await words(app)), 10_000);
  // The next try's install outlasts the long wait itself (2s here), and a take-back comes before it.
  const slower = () => app.run(`(globalThis.__wbHold = { "integration.install": 3000, "integration.disconnect": 600 }, true)`);
  const again = async (re) => {
    await app.run(`(__long = 2000, __live.parsed = {}, __live.started.length = 0, __seen.length = 0, __wbSent.length = 0, true)`);
    await press(app, re);
    const at = await sentAt(app);
    await sleep(Math.max(0, at + 2400 - (await app.run("Date.now()"))));
    const during = await words(app);
    assert.match(during, /Setting up/, "its tool is still on its way");
    assert.doesNotMatch(during, NOTE);
    const login = await until(() => app.run("__live.started[0] ?? 0"), 10_000);
    assert.ok(login > at + 2900, `the sign-in begins once the tool is there: ${login - at}ms`);
    assert.ok(await noted(), `said again, once this one is late too: ${await words(app)}`);
    for (const s of (await seen(app)).filter((s) => NOTE.test(s.text ?? ""))) assert.ok(s.t >= login + 1900, `said ${s.t - login}ms from its sign-in: ${s.text}`);
  };
  try {
    for (const k of KINDS.filter((k) => ["github", "wacli"].includes(k.id)))
      await t.test(`${k.kind} (${k.id})`, async () => {
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        await hold(app, 100);
        await app.run(`(__long = 1000, __live.parsed = {}, true)`);
        await press(app, k.press);
        assert.ok(await noted(), `the first try is late: ${await words(app)}`);
        await slower();
        await press(app, /^Stop waiting$/);
        await again(k.press);
        if (k.id === "github") {
          // Late, then there, then run out: the new code's try begins as clean.
          await app.run(`(__live.parsed = { device_code: "ABCD-1234", verification_uri: "https://github.com/login/device", expires_in_secs: 2 }, true)`);
          assert.ok(await until(async () => /ABCD-1234/.test(await words(app)), 10_000), await words(app));
          assert.ok(await until(() => button(app, /^Get a new code$/), 10_000), `it runs out: ${await words(app)}`);
          await again(/^Get a new code$/);
        }
        await press(app, /^Stop waiting$/);
        await closeSheet(app);
      });
  } finally {
    await app.close();
  }
});

test("a browser's slow setup keeps its one panel, its time and the member's place through every machine's heartbeat", { skip: why || false, timeout: 120_000 }, async (t) => {
  const { app, studio } = await world(t, [SHORT, BEAT]);
  try {
    const k = KINDS.find((k) => k.id === "your-browser");
    // A low window: the rows and the wait under them are taller than the sheet.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 400, deviceScaleFactor: 0, mobile: false });
    await load(app);
    unseed(app.hub, k.id);
    await openKind(app, k, studio.id);
    await hold(app, 20_000);
    await app.run("(__long = 3000, true)");
    await press(app, k.press);
    await sentAt(app);
    assert.ok(await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000), await words(app));
    await sleep(300);
    const from = await app.run(`(() => { const w = (globalThis.__wait = document.querySelector('.u-setup')); const b = w.closest('.u-sheet-b'); b.scrollTop = 0; return { t: Date.now(), scrolls: b.scrollHeight > b.clientHeight + 1 }; })()`);
    assert.ok(from.scrolls, "the member can scroll away from it");
    // More than the long wait of them, each well inside it: a wait begun again at each would never get there.
    for (let i = 0; i < 12; i++) {
      assert.equal(await app.run("__beat()"), true, "the machines' health is heard");
      await sleep(400);
      const now = await app.run(`(() => { const w = document.querySelector('.u-setup'); return { same: !!w && w === globalThis.__wait, one: document.querySelectorAll('.u-setup').length, top: w?.closest('.u-sheet-b')?.scrollTop }; })()`);
      assert.deepEqual(now, { same: true, one: 1, top: 0 }, `heartbeat ${i + 1}`);
    }
    assert.equal(await app.run(`document.querySelector('.u-setup-t').textContent`), "Still setting up BrowserSkill");
    const still = (await seen(app)).find((s) => s.title === "Still setting up BrowserSkill");
    assert.ok(still.t - from.t < 3400, `on its own time, not the last heartbeat's: ${still.t - from.t}ms`);
    await closeSheet(app);
  } finally {
    await app.close();
  }
});

test("a hub's own sign-in tried again at once is setting up from the press, its last try's take-back still going", { skip: why || false, timeout: 120_000 }, async (t) => {
  const { app, studio } = await world(t);
  const asked = (name) => app.run(`__wbSent.filter((s) => s.name === ${J(name)}).length`);
  try {
    const k = KINDS.find((k) => k.id === "zoho-cliq");
    unseed(app.hub, k.id);
    await openKind(app, k, studio.id);
    // Stopped with its profile still being made: the take-back waits for it to land.
    await app.run(`(globalThis.__wbHold = { "integration.profile_add": 6000 }, __wbSent.length = 0, true)`);
    await press(app, k.press);
    assert.ok(await until(async () => (await asked("integration.profile_add")) === 1, 10_000), await words(app));
    await press(app, /^Stop waiting$/);
    await until(() => button(app, k.press), 5000);
    await fill(app, k);
    await app.run(`(globalThis.__wbHold = { "integration.install": 1500 }, __seen.length = 0, true)`);
    await press(app, k.press);
    await sleep(1000);
    assert.equal(await asked("integration.install"), 1, "the take-back is still going: the second install is not asked for yet");
    assert.match(await words(app), /Setting up…/);
    for (const s of await seen(app)) assert.doesNotMatch(s.text ?? "", /Waiting for /, "nothing to wait for at the vendor's yet");
    // Stopped there, it is idle and says so: nothing is left setting up.
    await press(app, /^Stop waiting$/);
    assert.ok(await until(() => button(app, k.press), 5000), await words(app));
    assert.doesNotMatch(await words(app), /Setting up/);
    // Once more, to the end of it: the tool, then the vendor.
    await fill(app, k);
    await app.run("(__seen.length = 0, true)");
    await press(app, k.press);
    assert.ok(await until(async () => (await asked("integration.install")) === 2, 15_000), "installed once the take-back is over");
    for (const s of await seen(app)) assert.doesNotMatch(s.text ?? "", /Waiting for /);
    assert.ok(await until(async () => (await seen(app)).some((s) => k.next.test(s.text ?? "")), 10_000), await words(app));
    await closeSheet(app);
    assert.ok(await until(() => left(app.hub, k.id).length === 0, 10_000), "nothing left on the hub");
  } finally {
    await app.close();
  }
});

test("a harness updating is one wait, however often how it goes is read", { skip: why || false, timeout: 120_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    await load(app);
    await app.run(`(() => {
      const p = __pill.the();
      const read = p.read.bind(p);
      const mac = { node: "n-mac", name: "Studio Mac", online: true, installed: true, version: "1.2.0" };
      p.read = (name, ...rest) => name !== "harness.versions" ? read(name, ...rest) : read(name, ...rest).then((r) => ({ ...r, harnesses: [...(r.harnesses ?? []).filter((h) => h.harness !== "codex"), { ...(r.harnesses ?? []).find((h) => h.harness === "codex"), harness: "codex", nodes: [mac] }] }));
      globalThis.__reads = 0;
      globalThis.__state = { state: "updating" };
      p.harnessUpdates = async (harness) => (globalThis.__reads++, { harness, nodes: [{ node: "n-mac", installed_version: "1.2.0", latest_version: "1.3.0", ...globalThis.__state }] });
      location.hash = "#/settings/models/codex";
      return true;
    })()`);
    const WAIT = `document.querySelector('.us-page .hx-ver .u-setup-in')`;
    await app.until(`!!${WAIT}`, 20_000);
    const from = await app.run(`(globalThis.__wait = ${WAIT}, globalThis.__spin = ${WAIT}.querySelector('.u-spin'), globalThis.__state = { state: "updating", wait_reason: "Waiting for 2 running threads" }, globalThis.__reads)`);
    assert.ok(await until(() => app.run(`globalThis.__reads >= ${from} + 2`), 20_000), "read again, twice");
    await sleep(300);
    assert.match(await app.run(`document.querySelector('.us-page .hx-ver').innerText`), /Waiting for 2 running threads/, "the row follows what was read");
    assert.deepEqual(await app.run(`[${WAIT} === globalThis.__wait, ${WAIT}.querySelector('.u-spin') === globalThis.__spin, globalThis.__wait.isConnected]`), [true, true, true], "the same wait, neither spun nor said again");
    // Over: its end is what it came to.
    await app.run(`(globalThis.__state = { state: "current", installed_version: "1.3.0" }, true)`);
    assert.ok(await until(() => app.run(`!${WAIT} && /Up to date/.test(document.querySelector('.us-page .hx-ver').innerText)`), 15_000), await app.run(`document.querySelector('.us-page .hx-ver').innerText`));
  } finally {
    await app.close();
  }
});
