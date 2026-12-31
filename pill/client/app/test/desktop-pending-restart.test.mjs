// The desktop app's update on another screen of its hub, from end to end: a real hub told by the app's control server
// (stood in for, `desktop-app.mjs`), the running app beside it as a browser or a phone is. What each place says of it
// is in fleet.test.mjs; here, that it is the hub's word, live, and that a restart goes to the app and comes back as
// "Updating the hub".
//
// Run with `node --test test/desktop-pending-restart.test.mjs` (CHROME set, the app built).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd } from "./deliverables-seed.mjs";
import { desktopApp, onItsHub } from "./desktop-app.mjs";

const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const toasts = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')]`;
const toast = (words) => `${toasts}.find((c) => c.textContent.includes(${JSON.stringify(words)}))`;
const press = (words, label) => `[...${toast(words)}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(label)}).click()`;

test("An update the desktop app holds is said on another screen of its hub as it moves, and its restart from there ends in Updating the hub", async (t) => {
  const desktop = await desktopApp({ phase: "downloading", downloaded_bytes: 49_000_000 });
  let app;
  try {
    app = await onItsHub(desktop, () => openApp({ bare: true, signal: t.signal }));
    step("downloading: Updates follows its bytes");
    await app.run(`(location.hash = '#/settings/updates', true)`);
    const theirs = `document.querySelector('.us-page section[data-desktop-remote]')`;
    await app.until(`${theirs}?.querySelector('[data-pct]')?.textContent === '10%'`, 20_000);
    desktop.move({ phase: "downloading", downloaded_bytes: 245_000_000 });
    await app.until(`${theirs}?.querySelector('[data-pct]')?.textContent === '50%'`, 10_000);

    step("ready: said at once, everywhere");
    desktop.move({});
    await app.until(`${theirs}?.dataset.desktopRemote === 'ready'`, 10_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${toast("1.0.3 ready")}`, 10_000);
    assert.match(await app.run(`${toast("1.0.3 ready")}.textContent`), /Pending restart/);

    step("refused: why, and the app is as it was");
    desktop.answer = "settling";
    await app.run(press("1.0.3 ready", "Restart"));
    await app.until(`!!${toast("Last update still finishing")}`, 10_000);
    assert.equal(desktop.restarts, 1);
    desktop.answer = null;

    step("restarted: the app is asked once, and this screen says the hub is updating, to what");
    await app.until(`location.hash === '#/settings/updates' && ${theirs}?.dataset.desktopRemote === 'ready'`, 10_000);
    await app.run(`${theirs}.querySelector('.us-sec-a').click()`);
    await app.until(`document.querySelector('.uph[data-updating] .upht')?.textContent === 'Updating the hub to 1.0.3…'`, 10_000);
    assert.equal(desktop.restarts, 2);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(800);
    assert.equal(await app.run(`!!${toast("1.0.3 ready")}`), false, "said to wait for the restart it is in");
    assert.equal(await app.run(`${toasts}.some((c) => /not installed|not answering/i.test(c.textContent))`), false, "a restart that went said as one that did not");
    assert.deepEqual(desktop.wrong, [], "a request without the token, or for another host");
  } finally {
    await app?.close();
    desktop.close();
  }
});

test("Updated from another screen it counts down there, called off there it waits, and Auto-update restarts it only once it is on", async (t) => {
  const desktop = await desktopApp({ phase: "available" });
  let app;
  try {
    app = await onItsHub(desktop, () => openApp({ bare: true, signal: t.signal }));
    const theirs = `document.querySelector('.us-page section[data-desktop-remote]')`;
    const sheet = `document.querySelector('.u-sheet.dcd')`;
    const button = (within, label) => `[...(${within}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;
    step("Update: the app is asked, and to restart by itself");
    await app.run(`(location.hash = '#/settings/updates', true)`);
    await app.until(`!!${button(theirs, "Update")}`, 20_000);
    await app.run(`${button(theirs, "Update")}.click()`);
    await app.until(`!!${button(sheet, "Restart now")}`, 20_000);
    assert.deepEqual(desktop.asked, [["download", { auto_restart: true }]]);

    step("Cancel: called off in the app, and said to wait");
    await app.run(`${button(sheet, "Cancel")}.click()`);
    await app.until(`${theirs}?.querySelector('[data-pending]')?.textContent === 'Pending restart' && !${sheet}?.checkVisibility()`, 10_000);
    assert.deepEqual(desktop.asked.slice(1), [["cancel_restart", {}]]);

    step("Auto-update on: the hub has it count down, and takes that back once it is off");
    cmd(app.hub, "workspace.set_auto_update", { auto_update: "all" });
    await app.until(`!!${button(sheet, "Restart now")}`, 20_000);
    assert.deepEqual(desktop.asked.slice(2), [["schedule_restart", { delay_ms: 30_000, auto: true }]]);
    cmd(app.hub, "workspace.set_auto_update", { auto_update: "off" });
    await app.until(`!${sheet}?.checkVisibility()`, 20_000);
    assert.deepEqual(desktop.asked.slice(3), [["cancel_restart", { auto: true }]]);
    assert.equal(desktop.restarts, 0);
    assert.deepEqual(desktop.wrong, []);
  } finally {
    await app?.close();
    desktop.close();
  }
});

test("Pressed with no line, a Restart and a Cancel are said not to have gone, the countdown stands, and neither goes once the line is back", async (t) => {
  const desktop = await desktopApp();
  let app;
  try {
    app = await onItsHub(desktop, () => openApp({ bare: true, signal: t.signal }));
    const away = (yes) => fetch(`http://127.0.0.1:${app.port}/__demo/hub-away`, { method: "POST", body: JSON.stringify({ away: yes }) }).then((r) => assert.ok(r.ok));
    const line = (is) => app.until(`(__pill.the().status.line === 'open') === ${is}`, 30_000);
    const sheet = `document.querySelector('.u-sheet.dcd')`;
    const button = (label) => `[...(${sheet}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;

    step("Restart on the toast, the hub out of reach: said, and Updates opens");
    await app.until(`!!${toast("1.0.3 ready")}`, 20_000);
    await away(true);
    await line(false);
    await app.run(press("1.0.3 ready", "Restart"));
    await app.until(`!!${toast("No connection")}`, 10_000);
    await app.until(`location.hash === '#/settings/updates'`, 10_000);

    step("back: nothing was kept to be sent");
    await away(false);
    await line(true);
    await sleep(1_500);
    assert.equal(desktop.restarts, 0, "a Restart pressed offline went once the line was back");

    step("Cancel, the hub out of reach: not cancelled, and the countdown stays up");
    desktop.move({ restart_at: Date.now() + 60_000 });
    await app.until(`!!${button("Cancel")}?.checkVisibility()`, 10_000);
    await away(true);
    await line(false);
    await app.run(`${button("Cancel")}.click()`);
    await sleep(500);
    assert.equal(await app.run(`!!${sheet}?.checkVisibility()`), true, "put away before anything was called off");
    await app.until(`!!${toast("Restart not cancelled")}`, 10_000);
    assert.equal(await app.run(`!!${sheet}?.checkVisibility() && !!${button("Restart now")}`), true);

    step("back: it still counts, and Cancel goes now");
    await away(false);
    await line(true);
    await sleep(1_500);
    assert.deepEqual(desktop.asked, [], "a Cancel pressed offline went once the line was back");
    await app.run(`${button("Cancel")}.click()`);
    await app.until(`!${sheet}?.checkVisibility()`, 10_000);
    assert.deepEqual(desktop.asked, [["cancel_restart", {}]]);
    assert.equal(desktop.restarts, 0);
  } finally {
    await app?.close();
    desktop.close();
  }
});

test("A countdown that comes on a line just opened may be an old one: it reads what is left of it, not all of it", async (t) => {
  const desktop = await desktopApp();
  let app;
  try {
    app = await onItsHub(desktop, () => openApp({ bare: true, signal: t.signal }));
    const left = `Number(document.querySelector('.u-sheet.dcd [data-seconds]')?.textContent.replace('s', '') || NaN)`;
    // By that computer's clock, 16 s in: old, or one just begun there by a clock 16 s behind this one.
    const old = () => desktop.move({ restart_at: Date.now() + 14_000, updated_at_ms: Date.now() - 16_000 });
    const quiet = async () => {
      desktop.move({});
      await app.until(`!document.querySelector('.u-sheet.dcd')?.checkVisibility()`, 10_000);
      // As long as a screen hears that none is to come before it has seen one begin (`HEARD_FOR_MS`), and some.
      await sleep(9_500);
    };
    await app.until(`!!${toast("1.0.3 ready")}`, 20_000);

    step("heard on the line all along: it begins now, whatever that clock says");
    await quiet();
    old();
    await app.until(`${left} > 0`, 10_000);
    assert.ok((await app.run(left)) > 20, `${await app.run(left)} s`);

    step("the line opened again a moment before, and the page was never told that the last one went");
    await quiet();
    assert.ok((await app.run(`__pill.line.open()`)) > 0);
    await sleep(500);
    old();
    await app.until(`${left} > 0`, 10_000);
    assert.ok((await app.run(left)) <= 14, `${await app.run(left)} s`);
  } finally {
    await app?.close();
    desktop.close();
  }
});

test("The desktop app gone, nothing more is said of its update", async (t) => {
  const desktop = await desktopApp();
  let app;
  try {
    app = await onItsHub(desktop, () => openApp({ bare: true, signal: t.signal }));
    await app.until(`!!${toast("1.0.3 ready")}`, 20_000);
    desktop.close();
    await app.until(`!${toast("1.0.3 ready")}`, 20_000);
    await app.run(`document.querySelector('.sft .hm').click()`);
    await app.until(`!!document.querySelector('.hp .hs')`);
    assert.equal(await app.run(`!!document.querySelector('.hp [data-desktop-update]')`), false);
  } finally {
    await app?.close();
    desktop.close();
  }
});
