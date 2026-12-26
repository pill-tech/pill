// A hub reached at its tailnet address, and the waits on the way (waves/active #30264, #30402; Review 1 P2-4), as a
// person meets them in the browser:
// - the sign-in page asking an address: "Connecting" on Continue, busy, a hairline under it, and no live region muted
//   by `aria-busy`;
// - an https page given a plain tailnet address, typed or as a pairing link pasted: the mixed-content fault said as it
//   is, under the address the link named, with nothing sent to it;
// - a pairing link at a plain address on the local network: said to work only on the computer it came from, with nothing sent to it;
// - "Pair a device": the frame while each link is made (the first, a way switched, New link, Try again), a link whose
//   answer came after its screen went revoked, and the link on screen never;
// - "Add machine": the frame while a join command is made, and a command overtaken, or answered after the page went,
//   revoked.
// Each ask held in the page (`HOLD`) until the test lets it go, so the order is the test's, never the network's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { J, KEY, SECURE, TAIL, gate, typeAndSubmit } from "./tailnet-gate.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
// The hub's tailnet way is on and found, so "Pair a device" has a second ready way to switch to (as places.test.mjs).
process.env.PILL_HUB_TAILSCALE_URL = "https://test.tailnet.ts.net";

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const enrollments = (hub, kind) => ((rows(hub, "workspace")[0] ?? {}).enrollments ?? []).filter((e) => e.kind === kind);
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
/** Holds for the whole wait: what must not happen had its time to. */
const steady = async (ok, ms = 1_500) => {
  for (let i = 0; i < ms / 100; i++) {
    if (!ok()) return false;
    await new Promise((r) => setTimeout(r, 100));
  }
  return ok();
};

/** The Settings page on show, and its name. */
const PAGE = `document.querySelector('.us-page')`;
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent ?? '')`;

/**
 * Every request the page makes from here on, by address (`window.__asked`): its fetches and its WebSockets. Put in
 * once the page is up, so a pairing that never reloads the page is seen whole.
 */
const RECORD = `(() => {
  window.__asked = [];
  const f = window.fetch;
  window.fetch = (u, ...rest) => (window.__asked.push(String(u?.url ?? u)), f(u, ...rest));
  const W = window.WebSocket;
  window.WebSocket = class extends W { constructor(u, p) { window.__asked.push(String(u)); super(u, p); } };
  return true;
})()`;
const askedOf = (host) => `window.__asked.filter((u) => u.includes(${J(host)}))`;

/**
 * Commands held in the page before they reach the worker, by name (`__hold(name)`): each kept in order, sent when the
 * test lets it go (`__release(i)`, its args patched first when given), so a newer ask can overtake an older one.
 */
const HOLD = `(() => {
  const held = [];
  const names = new Set();
  const pm = Worker.prototype.postMessage;
  window.__hold = (name) => (names.add(name), true);
  window.__heldCount = () => held.length;
  window.__heldArgs = (i) => held[i]?.m.args ?? null;
  window.__release = (i, patch) => {
    const h = held[i];
    if (!h || h.sent) return false;
    h.sent = true;
    pm.call(h.w, patch ? { ...h.m, args: { ...h.m.args, ...patch } } : h.m, ...h.rest);
    return true;
  };
  Worker.prototype.postMessage = function (m, ...rest) {
    if (m && m.op === "cmd" && names.has(m.name)) return void held.push({ m, rest, w: this, sent: false });
    return pm.call(this, m, ...rest);
  };
})();`;

/** A signed-in app with `HOLD` in every page, opened afresh and caught up. */
async function heldApp(t) {
  const app = await openApp({ signal: t.signal });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until(`typeof __pill !== 'undefined' && typeof __hold === 'function' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
  return app;
}

test("the sign-in page: Connecting while it asks, the mixed-content fault under the address refused, a plain LAN link refused; nothing sent", async (t) => {
  const app = await gate(1440, 900);
  try {
    const open = async (origin) => {
      await app.send("Page.navigate", { url: `${origin}/` });
      await app.until(`!!document.querySelector('.gate input') && location.origin === ${J(origin)}`, 20_000);
      await app.run(RECORD);
    };

    await t.test("Continue says Connecting and is busy while the address is asked; no live region is busy", async () => {
      await open(app.origin);
      // The page is up: every fetch from now on never answers.
      await app.run(`window.fetch = (u) => (window.__asked.push(String(u?.url ?? u)), new Promise(() => {})), true`);
      await typeAndSubmit(app, ".gate input", TAIL);
      await app.until(`document.querySelector('.gate button[type=submit]')?.getAttribute('aria-busy') === 'true'`);
      const s = await app.run(`(() => {
        const b = document.querySelector('.gate button[type=submit]');
        return {
          text: b.textContent.trim(),
          disabled: b.disabled,
          sweep: !!document.querySelector('.gate .gst:not(.off)[data-hairline] .sytf.ind'),
          mutedLive: document.querySelectorAll('[role=status][aria-busy], [aria-live][aria-busy], [aria-busy] [role=status], [aria-busy] [aria-live]').length,
          asked: window.__asked.some((u) => u.includes(${J(TAIL)})),
        };
      })()`);
      assert.deepEqual(s, { text: "Connecting", disabled: true, sweep: true, mutedLive: 0, asked: true }, J(s));
    });

    await t.test("an https page given the tailnet address: the mixed-content fault, and nothing sent to it", async () => {
      await open(SECURE);
      await typeAndSubmit(app, ".gate input", TAIL);
      await app.until(`/plain http/.test(document.querySelector('#si-e')?.textContent ?? '')`);
      assert.deepEqual(await app.run(askedOf("100.64.0.10")), [], "refused before any request");
      assert.equal(await app.run(`document.querySelector('.gate button[type=submit]').textContent.trim()`), "Continue");
      assert.equal(await app.run(`document.querySelector('.gate input').getAttribute('aria-invalid')`), "true");
    });

    await t.test("an https page given a tailnet pairing link: Pairing refuses it, and the sign-in page says why under that address", async () => {
      await open(SECURE);
      await typeAndSubmit(app, ".gate input", `http://${TAIL}/#k=${KEY}&t=pd_x`);
      await app.until(`/plain http/.test(document.querySelector('#si-e')?.textContent ?? '')`, 20_000);
      const s = await app.run(`(() => ({
        address: document.querySelector('.gate input')?.value,
        hint: !!document.querySelector('#si-h'),
        described: document.querySelector('.gate input')?.getAttribute('aria-describedby'),
        pairing: !!document.querySelector('.gpg'),
        secret: /[#&](k|t)=/.test(location.hash),
      }))()`);
      assert.deepEqual(s, { address: TAIL, hint: false, described: "si-e", pairing: false, secret: false }, J(s));
      assert.deepEqual(await app.run(askedOf("100.64.0.10")), [], "nothing sent to the tailnet address, the link's token least of all");
      assert.equal(await app.run(`localStorage.getItem('pill.hub')`), null);
    });

    await t.test("a pairing link at a plain address on the local network: said to work only where it was made, nothing sent", async () => {
      await open(app.origin);
      await typeAndSubmit(app, ".gate input", `http://192.168.1.20:7420/#k=${KEY}&t=pd_x`);
      await app.until(`!!document.querySelector('#si-e')`, 20_000);
      assert.equal(await app.run(`document.querySelector('#si-e').textContent`), "This link only works on the computer it came from. There, choose pill.link, then copy the new link.");
      assert.deepEqual(await app.run(askedOf("192.168.1.20")), [], "the token never crosses the network in the clear");
      assert.equal(await app.run(`localStorage.getItem('pill.hub')`), null);
    });
  } finally {
    await app.close();
  }
});

test("Pair a device: the frame while each link is made; a link answered after its screen went is revoked, the one on screen never", async (t) => {
  const app = await heldApp(t);
  try {
    const link = `${PAGE}?.querySelector('.u-set-link')`;
    const code = `(${link}?.querySelector('code')?.textContent.trim() ?? '')`;
    const making = `!!${link}?.querySelector('[data-pending=link][role=status][aria-live=polite]:not([aria-busy]) .syt .sytf.ind')`;
    const before = new Set(enrollments(app.hub, "device").map((e) => e.id));
    const made = () => enrollments(app.hub, "device").filter((e) => !before.has(e.id));

    step("opened: the first link held, its frame in the code's place");
    await app.run(`__hold("device.pair_link")`);
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "devices", path: ["pair"] } })`);
    await app.until(`${TITLE} === 'Pair a device' && __heldCount() === 1 && ${making}`, 15_000);
    assert.equal(await app.run(code), "", "no code while it is made");

    step("another way chosen while the first is out: a new frame, a second link asked");
    const sel = `${PAGE}.querySelector('.u-set-choice select')`;
    const way = await app.run(`(() => { const s = ${sel}; return [...s.options].find((o) => o.value && o.value !== s.value && !o.disabled && !o.textContent.includes(','))?.value ?? null; })()`);
    assert.ok(way, "a second ready way to choose");
    await app.run(`(() => { const s = ${sel}; s.value = ${J(way)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`__heldCount() === 2 && ${making}`, 15_000);
    assert.equal(await app.run(`__heldArgs(1).via`), way);

    step("the second answers first: its link on screen");
    await app.run(`__release(1)`);
    await app.until(`!!${code} && !${making}`, 15_000);
    const shown = await app.run(code);
    assert.ok(await settle(() => made().length === 1), J(made()));
    const second = made()[0];

    step("the first answers after its screen went: revoked; the link on screen is not");
    await app.run(`__release(0)`);
    assert.ok(await settle(() => made().length === 2), J(made()));
    const first = made().find((e) => e.id !== second.id);
    assert.ok(await settle(() => enrollments(app.hub, "device").find((e) => e.id === first.id)?.revoked === true), `the overtaken link is revoked: ${J(made())}`);
    assert.ok(await steady(() => !enrollments(app.hub, "device").find((e) => e.id === second.id)?.revoked), "the link on screen is never revoked");
    assert.equal(await app.run(code), shown, "and stays on screen");

    step("New link: the frame again while it is made");
    await app.run(`__pill.the().send("token.revoke", { enrollment: ${J(second.id)} }).answer.then(() => true)`);
    await app.until(`[...${link}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'New link')`, 15_000);
    await app.run(`[...${link}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'New link').click()`);
    await app.until(`__heldCount() === 3 && ${making}`, 15_000);
    await app.run(`__release(2)`);
    await app.until(`!!${code} && ${code} !== ${J(shown)} && !${making}`, 15_000);
    const third = await app.run(code);
    assert.ok(await settle(() => made().length === 3), J(made()));
    const thirdRow = made().find((e) => e.id !== first.id && e.id !== second.id);

    step("Try again after a link that could not be made: the frame again, then the link");
    await app.run(`__pill.the().send("token.revoke", { enrollment: ${J(thirdRow.id)} }).answer.then(() => true)`);
    await app.until(`[...${link}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'New link')`, 15_000);
    await app.run(`[...${link}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'New link').click()`);
    await app.until(`__heldCount() === 4 && ${making}`, 15_000);
    // The hub refuses a link on the local network: this ask fails as any refused one does.
    await app.run(`__release(3, { via: "lan" })`);
    await app.until(`${link}.querySelector('.u-set-fail[role=alert]')?.textContent.trim() === "Couldn't make a pairing link."`, 15_000);
    await app.run(`[...${link}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Try again').click()`);
    await app.until(`__heldCount() === 5 && ${making} && !${link}.querySelector('.u-set-fail')`, 15_000);
    await app.run(`__release(4)`);
    await app.until(`!!${code} && ${code} !== ${J(third)} && !${making}`, 15_000);
    assert.ok(await settle(() => made().length === 4), J(made()));
    const last = made().find((e) => ![first.id, second.id, thirdRow.id].includes(e.id));
    assert.ok(await steady(() => !enrollments(app.hub, "device").find((e) => e.id === last.id)?.revoked), "the link on screen is not revoked");
  } finally {
    await app.close();
  }
});

test("Add machine: the frame while a join command is made; one overtaken, or answered after the page went, is revoked", async (t) => {
  const app = await heldApp(t);
  try {
    const making = `!!${PAGE}?.querySelector('[data-pending=join][role=status][aria-live=polite]:not([aria-busy]) .syt .sytf.ind')`;
    const ttl = `(${PAGE}?.querySelector('[data-ttl]')?.textContent ?? '')`;
    const before = new Set(enrollments(app.hub, "node").map((e) => e.id));
    const made = () => enrollments(app.hub, "node").filter((e) => !before.has(e.id));
    const revoked = (id) => enrollments(app.hub, "node").find((e) => e.id === id)?.revoked === true;

    step("opened: the single-use command held, its frame in the command's place");
    await app.run(`__hold("node.join_token")`);
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ["add"] } })`);
    await app.until(`${TITLE} === 'Add machine' && __heldCount() === 1 && ${making}`, 15_000);

    step("many machines chosen while it is out: a second command asked, the frame kept");
    await app.run(`${PAGE}.querySelector('.ptgr [role=switch]').click()`);
    await app.until(`__heldCount() === 2 && ${making}`, 15_000);
    assert.equal(await app.run(`__heldArgs(1).multi`), true);

    step("the second answers first: on screen");
    await app.run(`__release(1)`);
    await app.until(`${ttl}.includes('Any machine that runs it joins') && !${making}`, 15_000);
    assert.ok(await settle(() => made().length === 1), J(made()));
    const multi = made()[0];
    assert.equal(multi.multi, true, J(multi));

    step("the first answers after it was overtaken: revoked; the one on screen is not");
    await app.run(`__release(0)`);
    assert.ok(await settle(() => made().length === 2), J(made()));
    const single = made().find((e) => e.id !== multi.id);
    assert.ok(await settle(() => revoked(single.id)), `the overtaken command is revoked: ${J(made())}`);
    assert.ok(await steady(() => !revoked(multi.id)), "the command on screen is never revoked");
    assert.match(await app.run(ttl), /Any machine that runs it joins/);

    step("back to one machine, and the page left before the answer: revoked as it comes");
    await app.run(`${PAGE}.querySelector('.ptgr [role=switch]').click()`);
    await app.until(`__heldCount() === 3 && ${making}`, 15_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places" } })`);
    await app.until(`${TITLE} !== 'Add machine' && !document.querySelector('[data-pending=join]')`, 15_000);
    await app.run(`__release(2)`);
    assert.ok(await settle(() => made().length === 3), J(made()));
    const late = made().find((e) => e.id !== multi.id && e.id !== single.id);
    assert.ok(await settle(() => revoked(late.id)), `answered after the page went: revoked: ${J(made())}`);
    // The command it was asked to replace was off the screen already (the frame in its place): it goes too.
    assert.ok(await settle(() => revoked(multi.id)), `the command it replaced is revoked: ${J(made())}`);
  } finally {
    await app.close();
  }
});
