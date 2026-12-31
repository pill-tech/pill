// Connecting this computer to another device's Pill, and choosing again, in the built app against two real hubs and a
// real relay between them (`pill-link`): the way there from the guide, the other device's approval, the app on the other
// Pill, Settings' row and its way back, and the Pill on this computer as it was. The desktop shell is a stand-in
// (`desk-shell.mjs`); a browser on the computer goes the same way with none.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:net";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { deskShell } from "./desk-shell.mjs";

const BIN = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "redpill,onboarding_flow,onboarding_join", PILL_HUB_TAILSCALE_URL: "off" });

const hubOf = (app) => {
  const hub = (...args) => JSON.parse(execFileSync(resolve(BIN, "pill-hub"), [...args, "--data", app.hub], { maxBuffer: 1 << 26 }).toString());
  const rows = (kind) => hub("get", "rows", J({ kind })).result.map((r) => r.row);
  return { cmd: (name, args = {}) => hub("cmd", name, J(args)), rows, workspace: () => rows("workspace")[0], devices: () => rows("device").filter((d) => !d.revoked) };
};
/** The relay, and the other device's hub on it. */
async function other(t) {
  const port = await new Promise((r) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => r(port));
    });
  });
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("PILL_")));
  const start = () => spawn(resolve(BIN, "pill-link"), [], { env: { ...env, PILL_LINK_LISTEN: `127.0.0.1:${port}`, RUST_LOG: "warn" }, stdio: "ignore" });
  let relay = start();
  const hubs = async () => (await fetch(`http://127.0.0.1:${port}/healthz`).then((r) => r.json(), () => null))?.hubs;
  const app = await openApp({ bare: true, signal: t.signal });
  const hub = hubOf(app);
  for (let i = 0; i < 100 && (await hubs()) === undefined; i++) await wait(100);
  hub.cmd("workspace.set_connection", { relay_url: `http://127.0.0.1:${port}`, relay: true });
  for (let i = 0; i < 200 && (await hubs()) !== 1; i++) await wait(100);
  assert.equal(await hubs(), 1, "the other hub is on the relay");
  return {
    app,
    ...hub,
    link: () => hub.cmd("device.pair_link", { via: "relay" }).result.output.url,
    near: () => hub.cmd("device.pair_link", { via: "local" }).result.output.url,
    async asked() {
      for (let i = 0; i < 200; i++) {
        const w = hub.workspace().pairing_requests?.findLast((r) => r.state === "waiting");
        if (w) return w;
        await wait(100);
      }
      throw new Error("nothing asked to be let in");
    },
    approve: (request) => hub.cmd("device.approve_pairing", { request: request.id }),
    away: () => relay.kill("SIGKILL"),
    /** The relay up again, and the other hub on it. */
    async back() {
      relay = start();
      for (let i = 0; i < 900 && (await hubs()) !== 1; i++) await wait(100);
      assert.equal(await hubs(), 1, "the other hub is on the relay again");
    },
    async close() {
      relay.kill("SIGKILL");
      await app.close();
    },
  };
}

/** The other hub's own machine, on the page connected to it: a demo's hub runs none (`PILL_HUB_LOCAL_NODE` is off). */
const STUDIO = "nod_01J00000000000000000STUD10";
const itsMachine = (origin) => `(() => {
  if (location.origin !== ${J(origin)}) return;
  const merge = (kind, key, r) => (kind === "node" && key === ${J(STUDIO)} ? { id: key, name: "Studio Mac", os: "macOS 27" } : kind === "workspace" && r ? { ...r, local_node: ${J(STUDIO)} } : r);
  // As the page puts it up, before the hub's first row can have come.
  let kept;
  Object.defineProperty(window, "__pill", { configurable: true, get: () => kept, set: (v) => ((kept = v), v?.the && patch(v.the())) });
  const patch = (p) => {
    const row = p.row.bind(p), watch = p.watchRow.bind(p);
    p.row = (kind, key) => merge(kind, key, row(kind, key));
    p.watchRow = (kind, key, fn) => {
      if (key === ${J(STUDIO)}) queueMicrotask(() => fn(merge(kind, key, null)));
      return watch(kind, key, (r) => fn(merge(kind, key, r)));
    };
  };
})();`;

const H = `document.querySelector('.ofl #onb-h')?.textContent`;
const LINE = `document.querySelector('.ofl #ofl-join-s')?.textContent`;
const button = (words, root = ".ofl") => `[...document.querySelectorAll(${J(`${root} button`)})].find((b) => b.textContent.trim() === ${J(words)})`;
const press = (words, root) => `(${button(words, root)}.click(), true)`;
const put = (text) => `(() => { const i = document.querySelector('.ofl-link input'); i.value = ${J(text)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const APP = `typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 .col')`;
/** A page whose `until`, out of time, says what it showed instead. */
function telling(page) {
  const { until } = page;
  page.until = (js, ms) =>
    until(js, ms).catch(async (e) => {
      const shown = await page.run(`({ at: location.href.replace(/([#&][kt])=[^&]*/g, '$1='), h: ${H}, line: ${LINE}, field: (document.querySelector('.ofl-link input')?.value ?? '').slice(0, 24), on: document.activeElement?.tagName, buttons: [...document.querySelectorAll('button')].slice(-6).map((b) => b.textContent.trim().slice(0, 40)) })`).catch(String);
      const t0 = Date.now();
      await Promise.race([page.run(`new Promise((r) => requestAnimationFrame(() => r(true)))`).catch(() => {}), wait(5000)]);
      e.message += `\n  shown: ${J(shown)}; its next frame took ${Date.now() - t0} ms`;
      throw e;
    });
  return page;
}
/** Pastes a link and presses Connect; the question where something here stops is answered. */
async function connect(page, link, { asks } = {}) {
  await page.until(`!!document.querySelector('.ofl-link input')`, 20_000);
  await page.run(put(link));
  await page.until(`${button("Connect")}?.getAttribute('aria-disabled') === null`);
  await page.run(press("Connect"));
  if (!asks) return;
  await page.until(`!!document.querySelector('.u-confirm')`);
  await asks();
  await page.run(press("Connect", ".u-confirm"));
}
/** Through the relay's question, to waiting. */
async function through(page) {
  await page.until(`${H} === 'Check this link'`, 20_000);
  await wait(650);
  await page.run(press("Connect"));
  await page.until(`${H} === 'Approve it on your other device'`, 30_000);
}

test("the desktop app: connected to another device, disconnected, and back, with this computer's own Pill as it was", async (t) => {
  const here = await openApp({ signal: t.signal });
  const there = await other(t);
  const home = `http://127.0.0.1:${here.port}`;
  const shell = await deskShell(home);
  const own = hubOf(here);
  const page = telling(await here.page(`${shell.at()}/#/onboarding`, { script: `globalThis.__PILL_TEST__ = true;${shell.script}${itsMachine(shell.page())}`, heard: true }));
  try {
    const before = { devices: own.devices().map((d) => d.id).sort(), threads: own.rows("thread").map((r) => r.id) };
    await page.until(`!!document.querySelector('.ofl-have')`, 40_000);
    // The rest of the app is in, its own asks made (What's New's feed), before what is sent is counted.
    await page.until(`__pill?.whole === true`, 40_000);
    assert.equal(await page.run(`document.querySelector('.ofl-have').getAttribute('aria-label')`), "Already have Pill on another device? Connect to it");
    // Something of this computer's own, kept at its own address.
    await page.run(`(localStorage.setItem('probe', 'mine'), document.querySelector('.ofl-have').click(), true)`);
    await page.until(`${H} === 'Connect to another device'`);
    assert.equal(await page.run(`!!document.querySelector('.ofl-steps, .ofl-later')`), false, "no step of setting up, and no Later");

    await t.test("what could not work is said before anything is sent", async () => {
      await page.run(`(window.__sent = [], window.__ws = window.WebSocket, window.WebSocket = class { constructor(u) { __sent.push(u); throw new Error('no'); } }, window.__fetch = window.fetch, window.fetch = (u) => (__sent.push(String(u)), Promise.reject(new TypeError('no'))), true)`);
      for (const [text, said, kept] of [
        [there.near(), "This link only works on the computer it came from. There, choose pill.link, then copy the new link.", ""],
        [own.cmd("device.pair_link", { via: "local" }).result.output.url, "This link is from ", ""],
        ["hello there", "That isn't a pairing link.", "hello there"],
        ["https://pill.link/secret/k7wq2mxd4tzrn7vbaf3cjy6h5ps4legu#k=1&t=2", "That isn't a pairing link.", "https://pill.link/secret/k7wq2mxd4tzrn7vbaf3cjy6h5ps4legu#k=1&t=2"],
      ]) {
        await page.run(put(text));
        await page.run(press("Connect"));
        await page.until(`${LINE}?.startsWith(${J(said)})`);
        assert.equal(await page.run(`document.querySelector('.ofl-link input').value`), kept);
        await page.until(`document.activeElement === document.querySelector('.ofl-link input')`);
      }
      assert.deepEqual(await page.run(`__sent`), []);
      // While it is tried the field shows where it goes, never the end of it, where the caret was: tried again too.
      await page.run(`(window.__fetch2 = window.fetch, window.fetch = () => new Promise((r, no) => (window.__no = no)), true)`);
      await page.run(put(`https://studio.example/${"a".repeat(160)}/end`));
      const field = `document.querySelector('.ofl-link input')`;
      const atItsStart = `(() => { const i = ${field}; return i.readOnly && i.selectionStart === 0 && i.selectionEnd === 0 && i.scrollLeft === 0; })()`;
      await page.run(`(() => { const i = ${field}; i.focus(); i.setSelectionRange(i.value.length, i.value.length); i.scrollLeft = 1e6; return true; })()`);
      assert.ok((await page.run(`${field}.scrollLeft`)) > 0, "it is longer than the field");
      await page.run(press("Connect"));
      await page.until(atItsStart);
      await page.run(`(window.__no(new TypeError('no')), true)`);
      await page.until(`${button("Try again")}`);
      await page.run(`(() => { const i = ${field}; i.setSelectionRange(i.value.length, i.value.length); i.scrollLeft = 1e6; return true; })()`);
      await page.run(press("Try again"));
      await page.until(atItsStart);
      await page.run(press("Cancel"));
      await page.until(`${field}.value === '' && !${field}.readOnly`);
      await page.run(`(window.fetch = window.__fetch2, true)`);
      await page.run(`(window.WebSocket = window.__ws, window.fetch = window.__fetch, true)`);
    });

    await t.test("Cancel while it waits: the request ends, an approval after it lets nobody in, and nothing changed here", async () => {
      const devices = there.devices().length;
      await connect(page, there.link(), {
        asks: async () => {
          assert.match(await page.run(`document.querySelector('.u-confirm').textContent`), /Connect this (Mac|PC|computer) to another device\?.*turns off and keeps everything\. Switch back any time in Settings\./s);
        },
      });
      await through(page);
      assert.match(await page.run(`document.querySelector('.ofl-lede').textContent`), /It shows there as Maya's MacBook/);
      assert.match(await page.run(`document.querySelector('.ofl-left').textContent`), /^Expires in [0-3]:\d\d$/);
      const request = await there.asked();
      assert.equal(request.name, "Maya's MacBook", "the name both show");
      await page.run(press("Cancel"));
      await page.until(`${H} === 'Connect to another device'`);
      assert.equal(await page.run(`document.querySelector('.ofl-link input').value`), "", "the link was spent");
      for (let i = 0; i < 100 && there.workspace().pairing_requests.find((r) => r.id === request.id)?.state === "waiting"; i++) await wait(100);
      try {
        there.approve(request);
      } catch {
        /* refused by an exit code */
      }
      await wait(600);
      assert.equal(there.devices().length, devices);
      assert.deepEqual([shell.state.mode, shell.asked.length], ["local", 0]);
    });

    await t.test("approved, and not kept: said with no link asked for, and tried again with the same sign-in", async () => {
      shell.state.refuse = "key_store";
      await connect(page, there.link(), { asks: async () => {} });
      await through(page);
      assert.equal(shell.asked.length, 0, "nothing changes before the approval");
      const devices = there.devices().length;
      there.approve(await there.asked());
      await page.until(`/^Couldn't save the sign-in on this (Mac|PC|computer)$/.test(${H})`, 40_000);
      assert.equal(await page.run(`document.querySelector('.ofl-lede').textContent`), "Your other device approved it, so no new link is needed.");
      assert.equal(await page.run(`!!document.querySelector('.ofl input, .ofl .ofl-at')`), false, "no path and no field");
      await page.until(`document.activeElement?.id === 'onb-h'`);
      assert.deepEqual(await page.run(`[...document.querySelectorAll('.ofl-acts button')].map((b) => b.textContent.trim())`), ["Try again", "Back"]);
      assert.equal(await page.run(`!!document.querySelector('.ofl-bar').inert`), false, "it may be left here");
      assert.equal(there.devices().length, devices + 1, "the sign-in is kept for the next try");
      shell.state.refuse = null;
    });

    await t.test("left while it is being kept: the bar takes no press, and the switch it is on its way to still holds", async () => {
      shell.state.slow = 4000;
      const asked = shell.asked.length;
      await page.run(press("Try again"));
      await page.until(`${H} === 'Connected' && document.querySelector('.ofl-bar').inert`);
      assert.equal(await page.run(`!!document.querySelector('.ofl-bar [aria-label=Back]')`), false);
      // The logo, where a hand would press it, and Escape.
      assert.equal(await page.run(`(() => { const r = document.querySelector('.ofl-bar .onb-logo').getBoundingClientRect(); const e = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); e?.click(); return !!e?.closest('.ofl-bar'); })()`), false);
      await page.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
      assert.equal(await page.run(H), "Connected");
      // The browser's own Back is not the screen's to refuse.
      await page.run(`(location.hash = '#/onboarding', true)`);
      await page.until(`!!document.querySelector('.ofl-cp')`);
      assert.equal(shell.asked.length, asked, "the shell has not answered yet");
      await page.until(`location.origin === ${J(shell.page())} && ${APP}`, 40_000);
      await wait(1500);
      assert.ok(there.devices().some((d) => d.id === shell.state.entry.device), "never signed out there");
      assert.equal(await page.run(`!!__pill.the().status?.signedOut`), false);
      shell.state.slow = 0;
      shell.asked.shift();
    });

    await t.test("the app opens on the other device's Pill, its token in memory alone", async () => {
      await page.until(`__pill.the().status?.line === 'open' || document.querySelector('.isg') === null`, 40_000);
      const [cmd, args] = shell.asked[0];
      assert.equal(cmd, "connect");
      assert.deepEqual([args.entry.mode, args.local, "token" in args.entry], ["relay", "used", false]);
      const kept = JSON.parse(await page.run(`localStorage.getItem('pill.hub')`));
      assert.ok(!("token" in kept) && kept.hubKey === args.entry.hubKey && kept.device === args.entry.device, J(kept));
      assert.equal(await page.run(`Object.values(localStorage).some((v) => v.includes(${J(shell.state.token)}))`), false);
      assert.ok(there.devices().some((d) => d.id === args.entry.device && d.name === "Maya's MacBook"));
      // The machine the other hub runs on is not this computer: it is named, and the shell keeps its name.
      for (let i = 0; i < 100 && !shell.state.name; i++) await wait(100);
      assert.equal(shell.state.name, "Studio Mac");
    });

    await t.test("Settings: Connected to, in both places and in its search, and this device's own page", async () => {
      await page.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'general', path: [] } }), true)`);
      const row = `document.querySelector('[data-connected-to]')`;
      await page.until(`!!${row}`, 20_000);
      assert.ok((await page.run(`${row}.textContent`)).includes(shell.state.name));
      assert.equal(await page.run(`!!document.querySelector('[data-sign-out-here]')`), false, "one control for it on General");
      await page.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'devices', path: [] } }), true)`);
      await page.until(`!!${row} && !!document.querySelector('.u-row-n')`, 20_000);
      await page.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'devices', path: [${J(shell.state.entry.device)}] } }), true)`);
      await page.until(`!!document.querySelector('[data-sign-out-here]')`, 20_000);
    });

    await t.test("Disconnect: revoked there, everything of it gone from here, and this computer's Pill not started unasked", async () => {
      const { device } = shell.state.entry;
      await page.run(`(document.querySelector('[data-sign-out-here] button').click(), true)`);
      await page.until(`!!document.querySelector('.u-confirm')`);
      assert.match(await page.run(`document.querySelector('.u-confirm').textContent`), /Disconnect from Studio Mac\?.*Everything stays on Studio Mac\. This (Mac|PC|computer) has to be paired again to reconnect\./s);
      await page.run(press("Disconnect", ".u-confirm"));
      await page.until(`document.querySelector('[data-choosing]')?.dataset.choosing === 'welcome'`, 30_000);
      assert.ok(!there.devices().some((d) => d.id === device), "revoked there");
      assert.equal(await page.run(`localStorage.getItem('pill.hub')`), null);
      assert.deepEqual(await page.run(`[...document.querySelectorAll('.ofl-acts button')].map((b) => b.textContent.trim())`).then((b) => [/^Use this (Mac|PC|computer)$/.test(b[0]), b[1]]), [true, "Connect to another device"]);
      assert.equal(await page.run(`!!document.querySelector('.ofl-later, .ofl-have')`), false);
      // Loaded again, as when Pill was quit here: the same, on the page that comes, not on the one that goes.
      await page.run(`(window.__gone = true, location.reload(), true)`);
      await page.until(`!window.__gone && document.querySelector('[data-choosing]')?.dataset.choosing === 'welcome'`, 30_000);
    });

    await t.test("choosing: another device again, from there; and signed out by it, choosing once more", async () => {
      await page.run(press("Connect to another device"));
      await connect(page, there.link());
      await through(page);
      there.approve(await there.asked());
      await page.until(`location.origin === ${J(shell.page())} && ${APP}`, 40_000);
      await page.until(`!document.querySelector('.isg')`, 40_000);
      there.cmd("device.revoke", { device: shell.state.entry.device });
      await page.until(`!!document.querySelector('.sft .hm')`, 20_000);
      await wait(1500);
      await page.run(`(document.querySelector('.sft .hm').click(), true)`);
      await page.until(`!!document.querySelector('.hp .hsi')`, 20_000);
      assert.equal(await page.run(`document.querySelector('.hp .hsi').textContent.trim()`), "Sign in again");
      await page.run(`(document.querySelector('.hp .hsi').click(), true)`);
      await page.until(`document.querySelector('[data-choosing]')?.dataset.choosing === 'welcome'`, 30_000);
    });

    await t.test("the other device out of reach before the first sync ended: Choose again; its key store locked: said, and kept", async () => {
      await page.run(press("Connect to another device"));
      await connect(page, there.link());
      await through(page);
      there.approve(await there.asked());
      await page.until(`${H} === 'Connected'`, 30_000);
      there.away();
      const again = button("Choose again", ".isg");
      await page.until(`!!${again}`, 60_000);
      // Named, once it was ever heard.
      shell.state.name = "Studio Mac";
      await page.run(`(location.reload(), true)`);
      await page.until(`document.querySelector('.isg h1')?.textContent === "Can't reach Studio Mac" && !!${again}`, 60_000);
      // Asked first, over this screen and with the keyboard in it; Cancel keeps the pairing.
      await page.run(`(${again}.focus(), ${again}.click(), true)`);
      await page.until(`!!document.querySelector('.u-confirm') && document.activeElement?.textContent.trim() === 'Cancel'`);
      await wait(500);
      assert.match(await page.run(`document.querySelector('.u-confirm').textContent`), /Disconnect from Studio Mac\?.*Everything stays on Studio Mac\. This (Mac|PC|computer) has to be paired again to reconnect\./s);
      assert.equal(await page.run(`(() => { const r = ${button("Disconnect", ".u-confirm")}.getBoundingClientRect(); return !!document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)?.closest('.u-confirm'); })()`), true, "over the first sync's screen");
      await page.run(press("Cancel", ".u-confirm"));
      await page.until(`!document.querySelector('.u-confirm') && document.activeElement?.textContent.trim() === 'Choose again'`);
      assert.equal(shell.state.mode, "connected");
      const { token } = shell.state;
      Object.assign(shell.state, { fault: "key_store", token: null });
      await page.run(`(location.reload(), true)`);
      await page.until(`${H} === "Couldn't sign in"`, 30_000);
      assert.match(await page.run(`document.querySelector('.ofl-lede').textContent`), /^The sign-in saved on this (Mac|PC|computer) couldn't be read\.$/);
      await page.run(press("Try again"));
      await wait(500);
      assert.equal(await page.run(H), "Couldn't sign in");
      assert.equal(shell.state.mode, "connected", "the pairing is kept");
      Object.assign(shell.state, { token });
      await page.run(press("Try again"));
      await page.until(`!!${again}`, 60_000);
      await page.run(`(${again}.click(), true)`);
      await page.until(`!!document.querySelector('.u-confirm')`);
      await page.run(press("Disconnect", ".u-confirm"));
      await page.until(`!!document.querySelector('[data-choosing]') || ${button("Disconnecting", ".u-confirm")}?.getAttribute('aria-busy') === 'true'`);
      await page.until(`document.querySelector('[data-choosing]')?.dataset.choosing === 'welcome'`, 60_000);
      await there.back();
    });

    await t.test("the sign-in cannot be read and Choose again: nothing of the other device is left here", async () => {
      const copies = `indexedDB.databases().then((all) => all.map((d) => d.name).filter((n) => n.startsWith('pill-sync:')))`;
      await page.run(press("Connect to another device"));
      await connect(page, there.link());
      await through(page);
      there.approve(await there.asked());
      await page.until(`location.origin === ${J(shell.page())} && ${APP}`, 40_000);
      await page.until(`__pill.the().status?.line === 'open' && !document.querySelector('.isg')`, 60_000);
      await page.run(`(localStorage.setItem('pill:draft:new:home', 'not sent'), true)`);
      const { token } = shell.state;
      Object.assign(shell.state, { fault: "key_store", token: null, name: "Studio Mac" });
      await page.run(`(location.reload(), true)`);
      await page.until(`${H} === "Couldn't sign in"`, 30_000);
      assert.equal((await page.run(copies)).length, 1);
      assert.ok(await page.run(`localStorage.getItem('pill.hub')`));
      // One press is a question, and Cancel keeps it all.
      await page.run(press("Choose again"));
      await page.until(`!!document.querySelector('.u-confirm') && document.activeElement?.textContent.trim() === 'Cancel'`);
      await page.run(press("Cancel", ".u-confirm"));
      await page.until(`!document.querySelector('.u-confirm')`);
      assert.deepEqual([shell.state.mode, (await page.run(copies)).length, await page.run(`!!localStorage.getItem('pill.hub')`)], ["connected", 1, true]);
      await page.run(press("Choose again"));
      await page.until(`!!document.querySelector('.u-confirm')`);
      await page.run(press("Disconnect", ".u-confirm"));
      await page.until(`document.querySelector('[data-choosing]')?.dataset.choosing === 'welcome'`, 30_000);
      assert.equal(shell.state.mode, "choosing");
      assert.equal(await page.run(`localStorage.getItem('pill.hub')`), null);
      assert.deepEqual(await page.run(copies), [], "its copy, and what was not sent in it");
      assert.equal(await page.run(`Object.values({ ...localStorage }).some((v) => v.includes('not sent')) || !!localStorage.getItem('pill.wipe')`), false, "nor a draft, nor a mark left to delete one");
      assert.ok(token);
    });

    await t.test("Use this computer: failed, said; then as it was", async () => {
      shell.state.refuse = "start";
      await page.until(`!!document.querySelector('.ofl-acts .pri')`);
      await page.run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
      await page.until(`/^Pill couldn't start on this (Mac|PC|computer)\\.$/.test(document.querySelector('.ofl-under')?.textContent)`);
      shell.state.refuse = null;
      await page.run(press("Try again"));
      await page.until(`location.origin === ${J(home)} && ${APP}`, 40_000);
      assert.equal(await page.run(`localStorage.getItem('probe')`), "mine", "what its page kept is there");
      assert.deepEqual(own.devices().map((d) => d.id).sort(), before.devices);
      // A demo's routines make threads of their own meanwhile: none of those there before is gone.
      const now = new Set(own.rows("thread").map((r) => r.id));
      assert.deepEqual(before.threads.filter((id) => !now.has(id)), []);
    });
  } finally {
    await page.close().catch(() => {});
    await shell.close();
    await there.close();
    await here.close();
  }
});

test("a browser on the computer: it pairs first, is signed out here, then shows the other Pill, with a way out", async (t) => {
  const here = await openApp({ signal: t.signal });
  const there = await other(t);
  const own = hubOf(here);
  const page = telling(await here.page(`http://127.0.0.1:${here.port}/#/onboarding`, { script: "globalThis.__PILL_TEST__ = true;" }));
  try {
    await page.until(`!!document.querySelector('.ofl-have')`, 40_000);
    const me = await page.run(`__pill.the().status?.device ?? null`);
    const mine = own.devices().length;
    await page.run(`(document.querySelector('.ofl-have').click(), true)`);
    await connect(page, there.link(), {
      asks: async () => assert.match(await page.run(`document.querySelector('.u-confirm').textContent`), /Connect this browser to another device\?.*It signs out here\. Pair it again to come back\./s),
    });
    await through(page);
    assert.equal(own.devices().length, mine, "still signed in here while it waits");
    there.approve(await there.asked());
    await page.until(`(() => { try { return JSON.parse(localStorage.getItem('pill.hub')).mode === 'relay'; } catch { return false; } })()`, 40_000);
    await page.until(APP, 40_000);
    assert.equal(own.devices().length, mine - 1, `signed out here first (${me})`);
    assert.notEqual(await page.run(`location.hash`), "#/onboarding/join");
    await page.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'general', path: [] } }), true)`);
    await page.until(`!!document.querySelector('[data-sign-out-here]')`, 20_000);
    assert.equal(await page.run(`!!document.querySelector('[data-connected-to]')`), false, "the row is the desktop app's");
  } finally {
    await page.close().catch(() => {});
    await there.close();
    await here.close();
  }
});
