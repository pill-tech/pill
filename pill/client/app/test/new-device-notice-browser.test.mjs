// The hub's notice of a new device, in the real app against a real hub, on a desktop, a tablet and a phone: the device
// is signed out from it; signed out by itself, it is still told of, and dismissed; and on the new device itself it
// is read, never dismissed, nor cleared with the others.
// With NEW_DEVICE_SHOTS=<folder> each is gone through in Dark and Light, and each step's picture is kept there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const SHOTS = process.env.NEW_DEVICE_SHOTS ? resolve(process.env.NEW_DEVICE_SHOTS) : null;
const MODES = SHOTS ? ["ink", "paper"] : ["ink"];
const SIZES = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
];
// The notice open: beside the list where there is room, else in its sheet.
const OPEN = ":is(.u-sheet.mbi-sheet, .main.akv[data-notice])";
const CONFIRM = ".u-sheet.u-confirm";
const EARLIER = "Only a device paired earlier can dismiss this.";
const digest = (token) => `sha256:${createHash("sha256").update(token).digest("hex")}`;

/** A device paired by hand, and the hub's notice of it. */
function pair(hub, name, token) {
  cmd(hub, "device.pair", { name, public_key: digest(token) });
  const device = rows(hub, "device").find((d) => d.name === name);
  const notice = rows(hub, "notice").find((x) => x.key === `new-device:${device.id}`);
  assert.ok(notice, `${name} is told of`);
  return { device: device.id, notice: notice.id };
}

/**
 * The device signs itself out, on a line of its own with its own token: one command, as any screen sends it. Never the
 * hub's command line, which in a demo is no local key (`PILL_HUB_DEMO_SEATS`): its word there is the member's own.
 */
async function signsItselfOut(hub, device, token) {
  const ws = new WebSocket(`ws://${readFileSync(join(hub, "clients.addr"), "utf8").trim()}`);
  ws.binaryType = "arraybuffer";
  const say = (frame) => ws.send(Buffer.concat([Buffer.from([1, 0]), Buffer.from(J(frame))]));
  try {
    await new Promise((done, no) => {
      ws.onerror = () => no(new Error("the new device's line failed"));
      ws.onclose = () => no(new Error("the new device was not let in"));
      ws.onopen = () => say({ t: "hello", token });
      ws.onmessage = () => done();
    });
    say({ t: "cmd", id: `out-${device}`, name: "device.revoke", args: { device } });
    const out = () => rows(hub, "device").find((d) => d.id === device).revoked;
    for (let i = 0; i < 50 && !out(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(out(), true, "it signed itself out");
  } finally {
    ws.close();
  }
}

const button = (within, word) => `[...document.querySelectorAll(${J(`${within} button`)})].find((b) => b.textContent.trim() === ${J(word)} && b.getClientRects().length > 0)`;
const faceOf = (size, notice) => `document.querySelector(${J(size.phone ? `li.mbi-no[data-notice-id="${notice}"] > .mbi-face` : `li.akno[data-notice-id="${notice}"] > .akno-face`)})`;
const crossOf = (notice) => `document.querySelector(${J(`[data-k="x-${notice}"]`)})`;

async function at(app, size, mode) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: 0, mobile: !!size.phone });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!size.finger, ...(size.finger ? { maxTouchPoints: 5 } : {}) });
  await inbox(app, size, mode);
}

async function inbox(app, size, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
  await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  if (!size.phone) return;
  await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
  await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
}

function hands(app) {
  return {
    press: async (within, word) => {
      await app.until(`!!${button(within, word)}`, 10_000);
      await app.run(`(${button(within, word)}.click(), true)`);
    },
    shot: async (name) => {
      if (!SHOTS) return;
      await new Promise((r) => setTimeout(r, 700));
      await app.shot(join(SHOTS, `${name}.png`));
    },
    // Whole on the screen, its sheet come to rest: nothing the notice draws is cut or runs the page sideways.
    fits: async (what) => {
      const spilt = () => app.run(`(() => {
        const out = [...document.querySelectorAll(${J(`${OPEN} :is(button, .mbi-kept, .akn-kept)`)})].filter((b) => b.getClientRects().length > 0).map((b) => [b.textContent.trim(), b.getBoundingClientRect()]).filter(([, r]) => r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight).map(([w, r]) => [w, r.left, r.top, r.right, r.bottom].join(" "));
        return { out, over: document.scrollingElement.scrollWidth - innerWidth };
      })()`);
      let spill = await spilt();
      for (let i = 0; i < 30 && (spill.out.length || spill.over); i++) {
        await new Promise((r) => setTimeout(r, 100));
        spill = await spilt();
      }
      assert.deepEqual(spill, { out: [], over: 0 }, what);
    },
  };
}

test("a new device is signed out from its notice, at every size", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits } = hands(app);
  try {
    for (const size of SIZES) {
      for (const mode of MODES) {
        const name = `Pixel ${size.name}${mode === "paper" ? " light" : ""}`;
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const { device, notice } = pair(app.hub, name, `synthetic-${as}`);
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(notice)}`, 20_000);
        await shot(`${as}-1-list`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`!!${button(OPEN, "Sign out device")} && !!${button(OPEN, "Dismiss")}`, 10_000);
        assert.match(await app.run(`document.querySelector(${J(OPEN)}).textContent`), new RegExp(`A new device signed in.*${name} is signed in as`, "s"));
        const look = await app.run(`(() => { const s = getComputedStyle(${button(OPEN, "Sign out device")}); return { radius: parseFloat(s.borderTopLeftRadius), border: s.borderTopWidth, ink: s.borderTopColor, ring: s.boxShadow }; })()`);
        // Under a finger the kit's button has a clear border: its 44px target, never drawn.
        assert.ok(look.radius >= 16 && (look.border === "0px" || look.ink === "rgba(0, 0, 0, 0)") && look.ring === "none", `a capsule with no outline: ${J(look)}`);
        await fits(`${as}: the notice`);
        await shot(`${as}-2-notice`);
        await press(OPEN, "Sign out device");
        await app.until(`document.querySelector('${CONFIRM}')?.textContent.includes(${J(`Sign out ${name}?`)})`, 10_000);
        assert.equal(rows(app.hub, "device").find((d) => d.id === device).revoked, false, "asked first");
        // The question at the kit's own width, from the wide sheet too; a phone's is the screen's. Its laid-out width: the
        // one drawn is a little less while it opens.
        const wide = await app.run(`document.querySelector('${CONFIRM}').offsetWidth`);
        assert.equal(wide, size.phone ? size.width : 480, `${as}: the question's width`);
        await shot(`${as}-3-confirm`);
        await press(CONFIRM, "Sign out");
        await app.until(`!document.querySelector(${J(OPEN)}) && !document.querySelector('${CONFIRM}') && !${face}`, 15_000);
        await shot(`${as}-4-after`);
        assert.equal(rows(app.hub, "device").find((d) => d.id === device).revoked, true, "signed out");
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, true, "and its notice is put away");
      }
    }
  } finally {
    await app.close();
  }
});

test("a new device that signed itself out is still told of, with nothing left but Dismiss, at every size", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits } = hands(app);
  try {
    for (const size of SIZES) {
      for (const mode of MODES) {
        const name = `Pixel ${size.name}${mode === "paper" ? " light" : ""}`;
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const token = `synthetic-gone-${as}`;
        const { device, notice } = pair(app.hub, name, token);
        await signsItselfOut(app.hub, device, token);
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, false, "its notice stands");
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(notice)}`, 20_000);
        await shot(`${as}-8-signed-out-list`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`!!${button(OPEN, "Dismiss")}`, 10_000);
        const said = await app.run(`document.querySelector(${J(OPEN)}).textContent`);
        assert.match(said, new RegExp(`A new device signed in.*${name} signed in as .*It has since been signed out\\.`, "s"));
        assert.doesNotMatch(said, /sign it out/);
        assert.equal(await app.run(`!!${button(OPEN, "Sign out device")} || !!document.querySelector(${J(`${OPEN} :is(.mbi-kept, .akn-kept)`)})`), false, "nothing left to sign out, and no reason it cannot be dismissed");
        await fits(`${as}: the notice of a device signed out`);
        await shot(`${as}-9-signed-out-notice`);
        await press(OPEN, "Dismiss");
        await app.until(`!document.querySelector(${J(OPEN)}) && !${face}`, 15_000);
        // Sent once the toast with its Undo has gone.
        for (let i = 0; i < 100 && !rows(app.hub, "notice").find((x) => x.id === notice).past; i++) await new Promise((r) => setTimeout(r, 200));
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, true, "dismissed");
      }
    }
  } finally {
    await app.close();
  }
});

test("on the new device its notice has no Dismiss, and Clear all leaves it", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits } = hands(app);
  try {
    // This browser from now on: the new device, told its own token where a page is told the hub's.
    const token = "synthetic-new-browser";
    const { notice } = pair(app.hub, "New browser", token);
    const project = app.world.projects?.[0];
    const thread = rows(app.hub, "thread").find((x) => x.project === project)?.id;
    assert.ok(thread, "a thread to post as");
    const post = (key) => {
      cmd(app.hub, "notice.post", { project, thread, text: `Nightly build is green\n\nAll 412 tests passed (${key}).`, key }, thread);
      return rows(app.hub, "notice").find((x) => String(x.key).endsWith(key)).id;
    };
    app.on("Fetch.requestPaused", (p) => void app.send("Fetch.fulfillRequest", { requestId: p.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: "application/json" }], body: Buffer.from(J({ url: "/feed", token })).toString("base64") }).catch(() => {}));
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Storage.clearDataForOrigin", { origin: `http://127.0.0.1:${app.port}`, storageTypes: "all" });
    await app.send("Fetch.enable", { patterns: [{ urlPattern: "*/pill.json*" }] });

    // Where why there is no Dismiss stands from the words it is about, and whether a foot with nothing in it is drawn.
    const why = () => app.run(`(() => {
      const at = document.querySelector(${J(OPEN)}), line = at.querySelector('.mbi-kept, .akn-kept').getBoundingClientRect(), words = at.querySelector('.mbi-words, .akn-words').getBoundingClientRect(), foot = at.querySelector('.akn-foot');
      return { under: Math.round(line.top - words.bottom), start: Math.round(line.left - words.left), foot: !!foot && foot.getClientRects().length > 0 };
    })()`);
    for (const size of SIZES) {
      for (const mode of MODES) {
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const other = post(`other-${as}`);
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(other)}`, 20_000);
        await app.until(`!${crossOf(notice)}`, 5_000);
        await shot(`${as}-5-new-device-list`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`document.querySelector(${J(OPEN)})?.textContent.includes(${J(EARLIER)})`, 10_000);
        assert.equal(await app.run(`!!${button(OPEN, "Dismiss")} || !!${button(OPEN, "Sign out device")}`), false, "nor signed out from here");
        await fits(`${as}: the notice on the new device`);
        assert.deepEqual(await why(), { under: 12, start: 0, foot: false }, `${as}: why, under its words`);
        await shot(`${as}-6-new-device-notice`);
        if (size.phone) {
          // By its address (a notification pressed) a phone has it as a page: said the same, no empty foot under it.
          await inbox(app, size, mode);
          await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs", notice: ${J(notice)} } }), true)`);
          await app.until(`document.querySelector('.main.akv[data-notice]')?.textContent.includes(${J(EARLIER)})`, 10_000);
          await fits(`${as}: its page on the new device`);
          assert.deepEqual(await why(), { under: 12, start: 0, foot: false }, `${as}: why, under its words on its page`);
          await shot(`${as}-7-new-device-page`);
        }
        await inbox(app, size, mode);
        await app.until(`!!${face} && !!${crossOf(other)}`, 20_000);
        await press(".main.akn", "Clear all");
        await app.until(`!${faceOf(size, other)} && !!${face}`, 5_000);
        // With nothing left it may clear, it is not offered.
        await app.until(`!${button(".main.akn", "Clear all")}`, 5_000);
        // Sent once the toast with its Undo has gone: the other is dismissed, and this one never was asked to be.
        for (let i = 0; i < 100 && !rows(app.hub, "notice").find((x) => x.id === other).past; i++) await new Promise((r) => setTimeout(r, 200));
        assert.equal(rows(app.hub, "notice").find((x) => x.id === other).past, true, "the other is dismissed");
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, false, "the new device's stands");
      }
    }
  } finally {
    await app.close();
  }
});
