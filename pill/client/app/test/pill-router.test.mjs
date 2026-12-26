// Settings, Models against a real hub and stand-in pill-routers on this
// machine: not connected, pill-router's row first under Providers says so and
// opens the page with Connect (UNIFIED_SPEC 7.12, Models); the connect page checks the address as the hub does and looks at it first
// (`pill_router.probe`, a read, with the key typed and never the one the hub
// keeps; a look overtaken by an edit is dropped), then connects. Connected,
// one row opens its page: its models each on or off, On, Sync now, Change
// connection (a move with a key kept waits for the key again), how it says
// Key needed and Unreachable, and Disconnect, which names the harnesses on
// it and gives the keyboard back to Connect. A harness's page offers
// pill-router as another way in (`harness.set_auth`); moving off it says
// nothing false; and the model picker then offers that harness only what
// pill-router serves it. Add provider offers pill-router first while none is
// connected; the connect page puts the harnesses not set up on it in the same
// action; its page switches each harness on or off it (Pi, on API providers
// alone, stays on while no provider can take it). At 1440px and 390px, with
// no mid-dot or dash.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { back, backLeavesModels } from "./settings-back.mjs";
import { chipOf, closePicker, openPicker, showView, shownRows } from "./model-picker-ui.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const settle = async (ok) => {
  for (let i = 0; i < 150 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const BAD = /[·—–]/;
const NEAR = "Use https://, or http:// only on this machine, your private network or your tailnet";
const step = (what) => console.log(`step: ${what}`);
// Settings is a place with addresses, not a window (UNIFIED_SPEC 7.12): a page is `.us-page`, its bar's name `#us-t`.
const dialog = `document.querySelector('.us-page')`;
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
// A harness's row on the page Models (an installed one is a button to its page), and one not installed, with Install.
const hnRow = (label) => `[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] > li:not(.u-set-install) button.u-row')].find((el) => el.querySelector('.u-row-n')?.textContent === ${J(label)})`;
const hnWords = (label) => `${hnRow(label)}?.querySelector('.u-set-v')?.textContent`;
const notInstalled = (label) => `[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] > li.u-set-install')].find((el) => el.querySelector('.u-row-n')?.textContent === ${J(label)})`;
// pill-router's row: first under Providers, connected or not.
const prRow = `document.querySelector('.us-page ul[aria-label=Providers] > li:first-child .u-row')`;
const prWords = `${prRow}?.querySelector('.u-set-v')?.textContent`;
const seg = `document.querySelector('.us-page .hx-seg')`;
const segItems = `[...(${seg}?.querySelectorAll('[data-slot=segmented-control-item]') ?? [])]`;
const segItem = (words) => `${segItems}.find((b) => b.textContent.trim() === ${J(words)})`;
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const field = (form, label) => `[...${form}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})?.querySelector('input')`;
const fieldRow = (form, label) => `[...${form}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})`;
const typeIn = (input, words) => `(() => { const e = ${input}; if (!e) return false; e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
// A fact of a page of Models: a row of its ledger (Wave C, #13007), by its name.
const kv = (k) => `[...document.querySelectorAll('.us-page .acx-rows > li')].find((r) => r.querySelector('.u-row-n')?.textContent.trim() === ${J(k)})`;
const modelRow = (id) => `[...document.querySelectorAll('.us-page .pr .acx-ml > li')].find((li) => li.querySelector('.u-row-n')?.textContent === ${J(id)})`;
const box = (el) => `(() => { const r = (${el}).getBoundingClientRect(); return { left: Math.round(r.left), width: Math.round(r.width), height: Math.round(r.height) }; })()`;
// How it stands in a word: its State row, there only while there is a word to say.
const headLine = `${kv("State")}?.querySelector('.u-set-v')?.textContent ?? ''`;
const connWords = `${kv("Connection")}?.querySelector('.u-set-v')?.textContent ?? ''`;
const sent = (name) => `window.__sent.filter((c) => c.name === ${J(name)}).map((c) => c.args)`;

/** Every command the page sends, and every read it makes, kept and passed on to the hub as they are. */
const RECORD = `(() => {
  if (window.__sent) return true;
  const p = __pill.the();
  window.__sent = [];
  window.__reads = [];
  const send = p.send.bind(p);
  const read = p.read.bind(p);
  p.send = (name, args, opts) => (window.__sent.push({ name, args }), send(name, args, opts));
  p.read = (name, args) => (window.__reads.push({ name, args }), read(name, args));
  return true;
})()`;

/**
 * A stand-in pill-router: `/v1/capabilities` as pill-router 0.2 answers it, any other path 404. `mode` makes it refuse
 * the key (`key`, 401) or fail (`down`, 500); `delay` holds each answer back. What it was sent, kept.
 */
async function standIn() {
  const capabilities = {
    service: "pill-router",
    version: "0.2.0",
    auth: { data_plane_protected: false },
    grant_brokers: { antigravity: { available: false } },
    models: [
      { id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex", "opencode"] },
      { id: "claude-opus-5-5", wires: ["anthropic"], recommended_harnesses: ["claude-code"] },
    ],
  };
  const me = { seen: [], mode: "ok", delay: 0 };
  const server = createServer((req, res) => {
    me.seen.push({ path: req.url, authorization: req.headers.authorization ?? null });
    const answer = () => {
      if (req.url !== "/v1/capabilities") return (res.writeHead(404, { "content-type": "application/json" }), res.end("{}"));
      if (me.mode === "key") return (res.writeHead(401, { "content-type": "application/json" }), res.end("{}"));
      if (me.mode === "down") return (res.writeHead(500, { "content-type": "application/json" }), res.end("{}"));
      res.writeHead(200, { "content-type": "application/json" });
      res.end(J(capabilities));
    };
    if (me.delay) setTimeout(answer, me.delay);
    else answer();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  me.url = `http://127.0.0.1:${server.address().port}`;
  me.close = () => server.close();
  return me;
}

async function openHarnesses(app) {
  await app.run(`window.__pill.openSystem("Harnesses", null, true)`);
  await app.until(`${title} === 'Models'`, 15_000);
  await app.until(`!!${hnRow("Claude Code")}?.querySelector('.u-set-v') && !!${prRow}`, 15_000);
}

async function openRouterPage(app) {
  await app.until(`${prRow}?.querySelector('.u-row-n')?.textContent === 'pill-router' && ${prWords} !== 'Not connected'`, 15_000);
  await app.run(`${prRow}.click()`);
  await app.until(`${title} === 'pill-router' && !!${kv("Address")}`, 15_000);
}

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`pill-router at ${width}px: connect after a check and a look, its page and its states, Codex and OpenCode on it, the picker, then disconnected`, async (t) => {
    const router = await standIn();
    const moved = await standIn();
    const app = await openApp({ width, height, signal: t.signal });
    const phone = width <= 600;
    try {
      if (phone) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.run(RECORD);

      // The card with its sentence and Connect is retired (7.12, Models: "Providers", pill-router first, "Not
      // connected" while none is; pill-router's page, not connected, holds the primary Connect).
      step("not connected: pill-router's row, first under Providers, says so and opens Connect");
      await openHarnesses(app);
      assert.equal(await app.run(`${prRow}.querySelector('.u-row-n')?.textContent`), "pill-router");
      assert.equal(await app.run(prWords), "Not connected");
      assert.equal(await app.run(`!!${prRow}.querySelector('.u-set-v.fault')`), false, "not connected is no fault");
      if (phone) assert.ok((await app.run(box(prRow))).height >= 44, "pill-router's row under 44px on a phone");

      step("Add provider: pill-router first while none is connected, opening its connect page");
      await app.run(`${button(dialog, "Add provider")}.click()`);
      await app.until(`${title} === 'Add provider' && !!document.querySelector('.us-page .acx-add .acx-router')`);
      assert.equal(await app.run(`document.querySelector('.us-page .acx-add .u-set-sec').classList.contains('acx-router')`), true, "pill-router's section first");
      assert.equal(await app.run(`document.querySelector('.us-page .acx-router .u-row-n')?.textContent`), "pill-router");
      assert.ok((await app.run(`document.querySelectorAll('.us-page .acx-add [aria-label="API providers"] li.acx-preset').length`)) >= 5, "the API providers stay under it");
      if (phone) assert.ok((await app.run(box(`document.querySelector('.us-page .acx-router button.u-row')`))).height >= 44, "pill-router's row under 44px on a phone");
      await app.run(`document.querySelector('.us-page .acx-router button.u-row').click()`);
      await app.until(`${title} === 'Connect pill-router'`);
      // Back goes where it came from, each named by its own title: Add provider, then Models.
      await back(app, "Add provider");
      await back(app, "Models");

      step("connect: an address the hub refuses is said plainly, and nothing is offered for it");
      await app.run(`${prRow}.click()`);
      await app.until(`${title} === 'Connect pill-router'`);
      const form = `document.querySelector('.us-page form[aria-label="Connect pill-router"]')`;
      await app.until(`!!${form}`);
      const connectBtn = button(form, "Connect");
      assert.ok(await app.run(`${connectBtn}.classList.contains('pri') && !${connectBtn}.classList.contains('flush')`), "Connect is the page's primary");
      if (phone) assert.ok((await app.run(box(connectBtn))).height >= 44, "Connect under 44px on a phone");
      assert.equal(await app.run(`${field(form, "Address")}.value`), "http://127.0.0.1:8317");
      assert.equal(await app.run(`${field(form, "API key")}.type`), "password");
      assert.equal(await app.run(`${field(form, "API key")}.placeholder`), "Leave blank if none");
      assert.ok(await app.run(typeIn(field(form, "Address"), "http://my-server:8317")));
      await app.until(`${fieldRow(form, "Address")}?.querySelector('.pr-why')?.textContent === ${J(NEAR)}`);
      assert.equal(await app.run(`${button(form, "Test connection")}.disabled && ${button(form, "Connect")}.disabled`), true);
      // Disabled reads as disabled: Connect drops its fill, Test connection fades, neither offers a pointer.
      // Read once its fade is done: a kit button eases its opacity, and a style read mid-fade says where it started.
      const styleOf = (b) => `(() => { const e = ${b}; for (const a of e.getAnimations()) a.finish(); const c = getComputedStyle(e); return { cursor: c.cursor, background: c.backgroundColor, opacity: c.opacity }; })()`;
      const offConnect = await app.run(styleOf(button(form, "Connect")));
      const offTest = await app.run(styleOf(button(form, "Test connection")));
      assert.equal(offConnect.cursor, "default");
      assert.notEqual(offConnect.background, "rgba(0, 0, 0, 0)", "a disabled Connect with no fill");
      // Test connection is the kit's button (Wave C, #13007): faded to the kit's dim (`--u-dim`), as every disabled one is.
      assert.deepEqual([offTest.opacity, offTest.cursor], ["0.45", "default"], J(offTest));
      // With its problem under it, the Address label stays level with the field (desktop: label beside the field).
      if (!phone) {
        const level = await app.run(`(() => { const r = ${fieldRow(form, "Address")}; const l = r.querySelector(':scope > .ilb').getBoundingClientRect(); const i = r.querySelector('input').getBoundingClientRect(); return Math.abs(l.top - i.top); })()`);
        assert.ok(level <= 4, `the Address label sits ${level}px off its field`);
      }

      step("a look overtaken by an edit is dropped, and Test is offered again at once");
      assert.ok(await app.run(typeIn(field(form, "Address"), router.url)));
      await app.until(`!${fieldRow(form, "Address")}.querySelector('.pr-why')`);
      const onConnect = await app.run(styleOf(button(form, "Connect")));
      assert.notEqual(onConnect.background, offConnect.background, "Connect looks the same enabled and disabled");
      assert.notEqual(onConnect.cursor, "default");
      assert.equal((await app.run(styleOf(button(form, "Test connection")))).opacity, "1");
      router.delay = 1500;
      await app.run(`${button(form, "Test connection")}.click()`);
      await app.until(`${form}.querySelector('.pr-test .q')?.textContent === 'Testing'`);
      assert.ok(await app.run(typeIn(field(form, "API key"), "x")));
      assert.ok(await app.run(typeIn(field(form, "API key"), "")));
      assert.equal(await app.run(`${form}.querySelector('.pr-test .q').textContent`), "");
      assert.equal(await app.run(`${button(form, "Test connection")}.disabled`), false, "Test is offered again at once");
      await sleep(2500);
      assert.equal(await app.run(`${form}.querySelector('.pr-test .q').textContent`), "", "the overtaken look's answer is dropped");
      router.delay = 0;

      step("the harnesses to put on it: each not set up chosen to start, one that runs left as it is");
      const route = `${form}.querySelector('.pr-route')`;
      await app.until(`!!${route} && ${route}.querySelectorAll('li').length > 0`, 15_000);
      const choices = await app.run(`[...${route}.querySelectorAll('li')].map((li) => ({ h: li.dataset.harness, words: li.querySelector('.u-row-s')?.textContent ?? '', on: li.querySelector('[role=switch]').getAttribute('aria-checked') === 'true' }))`);
      // Not set up: chosen to start. Signed in, or on an API provider: left as it is.
      for (const c of choices.filter((c) => c.words === "Not set up")) assert.equal(c.on, true, `not set up, so chosen to start: ${J(c)}`);
      for (const c of choices.filter((c) => c.words === "Signed in" || /^API: /.test(c.words))) assert.equal(c.on, false, `it runs, so left as it is: ${J(c)}`);
      assert.ok(choices.some((c) => c.h === "codex"), J(choices));
      if (phone) assert.ok(await app.run(`[...${route}.querySelectorAll('li .u-row')].every((r) => r.getBoundingClientRect().height >= 44)`), "a harness row under 44px on a phone");
      // The list takes its row's whole value column, and its label stands by the first harness, not the list's middle.
      const routeBox = await app.run(`(() => { const ul = ${route}; const v = ul.closest('.stfv').getBoundingClientRect(); const u = ul.getBoundingClientRect(); const l = ul.closest('.stfr').querySelector(':scope > .ilb .kl').getBoundingClientRect(); const first = ul.querySelector('li').getBoundingClientRect(); return { list: u.width, column: v.width, label: l.top + l.height / 2, firstMid: first.top + first.height / 2, firstTop: first.top, firstBottom: first.bottom }; })()`);
      assert.ok(routeBox.list >= routeBox.column * 0.9, `the harness list fills its column: ${J(routeBox)}`);
      if (!phone) assert.ok(routeBox.label >= routeBox.firstTop && routeBox.label <= routeBox.firstBottom, `Harnesses stands by the first row: ${J(routeBox)}`);
      // Codex stays off it here: its own page puts it on below.
      if (choices.find((c) => c.h === "codex")?.on) {
        await app.run(`${route}.querySelector('li[data-harness=codex] [role=switch]').click()`);
        await app.until(`${route}.querySelector('li[data-harness=codex] [role=switch]').getAttribute('aria-checked') === 'false'`);
      }
      const routed = choices.filter((c) => c.on && c.h !== "codex").map((c) => c.h);
      assert.deepEqual(await app.run(sent("harness.set_auth")), [], "choosing sends nothing before Connect");

      step("a look, then Connect");
      await app.run(`${button(form, "Test connection")}.click()`);
      const said = await app.until(`(() => { const t = ${form}.querySelector('.pr-test .q')?.textContent; return t && t !== 'Testing' ? t : ''; })()`, 20_000);
      assert.equal(said, "Reachable, version 0.2.0, 2 models, Open");
      const probes = await app.run(`window.__reads.filter((r) => r.name === 'pill_router.probe').map((r) => r.args)`);
      assert.deepEqual(probes, [{ url: router.url }, { url: router.url }]);
      assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name.startsWith('pill_router.'))`), [], "a look changes nothing");
      assert.ok(!rows(app.hub, "workspace")[0]?.pill_router, "not connected by a look");
      assert.ok(router.seen.every((s) => s.authorization === null), "no key typed: none sent");
      await app.run(`${button(form, "Connect")}.click()`);
      await app.until(`${title} === 'pill-router'`, 20_000);
      assert.deepEqual(await app.run(sent("pill_router.connect")), [{ url: router.url }]);
      // Every harness chosen was put on it before its page opened, in one action.
      assert.deepEqual(await app.run(sent("harness.set_auth")), routed.map((h) => ({ harness: h, mode: "pill_router" })));
      for (const h of routed) assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.[h]?.mode === "pill_router"), `${h} on pill-router`);

      step("its page: address, models synced, each on or off");
      await app.until(`!!${modelRow("gpt-6-sol")} && !!${modelRow("claude-opus-5-5")}`, 20_000);
      assert.equal(await app.run(`${kv("Address")}.querySelector('.u-set-v').textContent`), router.url);
      assert.match(await app.run(connWords), /^Synced (now|\d+m), 2 models, Open$/);
      assert.deepEqual(await app.run(`[...${modelRow("gpt-6-sol")}.querySelectorAll('.tag')].map((t) => t.textContent)`), ["Responses", "Chat"]);
      await app.run(`${modelRow("claude-opus-5-5")}.querySelector('[role=switch]').click()`);
      await app.until(`window.__sent.some((c) => c.name === 'pill_router.set_model')`);
      assert.deepEqual(await app.run(sent("pill_router.set_model")), [{ model: "claude-opus-5-5", enabled: false }]);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.pill_router?.models?.["claude-opus-5-5"]?.enabled === false));
      const looks = router.seen.length;
      await app.run(`${button(`${kv("Connection")}`, "Sync now")}.click()`);
      assert.ok(await settle(() => router.seen.length > looks), "Sync now looks again");
      assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash on pill-router's page");

      step("its page: Harnesses between Connection and Models, a switch each, Harnesses no longer a fact");
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page .pr > .u-set-sec > h2')].map((h) => h.textContent.trim())`), ["Connection", "Harnesses", "Models"]);
      assert.equal(await app.run(`!!${kv("Harnesses")}`), false, "no read-only Harnesses fact");
      const hRow = (h) => `document.querySelector('.us-page .pr-harnesses li[data-harness=${h}]')`;
      const hSwitch = (h) => `${hRow(h)}?.querySelector('[role=switch]')`;
      await app.until(`!!${hSwitch("codex")}`, 15_000);
      for (const h of routed) assert.equal(await app.run(`${hSwitch(h)}.getAttribute('aria-checked')`), "true", h);
      assert.equal(await app.run(`${hSwitch("codex")}.getAttribute('aria-checked')`), "false");
      assert.equal(await app.run(`${hRow("codex")}.querySelectorAll('.dot, [class*=dot]').length`), 0, "no status dot");
      if (phone) assert.ok((await app.run(box(`${hRow("codex")}.querySelector('.u-row')`))).height >= 44, "a harness row under 44px on a phone");
      let authBase = (await app.run(sent("harness.set_auth"))).length;
      await app.run(`${hSwitch("codex")}.click()`);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.mode === "pill_router"), "Codex on by its switch");
      await app.until(`${hSwitch("codex")}.getAttribute('aria-checked') === 'true' && !${hSwitch("codex")}.disabled`, 15_000);
      await app.run(`${hSwitch("codex")}.click()`);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.mode === "account"), "Codex back on its account, off by its switch");
      await app.until(`${hSwitch("codex")}.getAttribute('aria-checked') === 'false'`, 15_000);
      assert.deepEqual((await app.run(sent("harness.set_auth"))).slice(authBase), [{ harness: "codex", mode: "pill_router" }, { harness: "codex", mode: "account" }]);
      assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash on pill-router's page");

      step("its row: how it stands, in plain words");
      // Connect, once connected, gave its place to pill-router's page: Back goes to Models, not to a Connect that would
      // send it on to pill-router's page again.
      await back(app, "Models");
      await app.until(`${prWords} === '1 model'`, 15_000);
      assert.equal(await app.run(`[...document.querySelectorAll('.us-page ul[aria-label=Providers] .u-row-n')].filter((n) => n.textContent === 'pill-router').length`), 1, "connected: one row, no second title");
      assert.equal(await app.run(`${prRow}.querySelectorAll('.dot, [class*=dot]').length`), 0, "no status dot");
      // Connected: Add provider no longer offers it.
      await app.run(`${button(dialog, "Add provider")}.click()`);
      await app.until(`${title} === 'Add provider' && !!document.querySelector('.us-page .acx-add li.acx-preset')`);
      assert.equal(await app.run(`!!document.querySelector('.us-page .acx-router')`), false, "pill-router offered while connected");
      await back(app, "Models");

      step("On: off, then on again");
      await openRouterPage(app);
      const on = `${kv("On")}.querySelector('[role=switch]')`;
      assert.equal(await app.run(`${on}.getAttribute('aria-checked')`), "true");
      await app.run(`${on}.click()`);
      // Off is said by On and by Connection; State says nothing a row below already says (audit #13744, P2-3).
      await app.until(`${on}.getAttribute('aria-checked') === 'false' && (${connWords}) === 'Off' && (${headLine}) === ''`, 15_000);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.pill_router?.enabled === false));
      await app.run(`${on}.click()`);
      await app.until(`${on}.getAttribute('aria-checked') === 'true' && !${on}.disabled`, 15_000);
      assert.deepEqual(await app.run(sent("pill_router.update")), [{ enabled: false }, { enabled: true }]);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.pill_router?.enabled === true));

      step("Change connection: a key, then a move that waits for the key again");
      const sheet = `document.querySelector('.us-page form[aria-label="Change pill-router connection"]')`;
      await app.run(`${button(dialog, "Change connection")}.click()`);
      await app.until(`!!${sheet}`);
      assert.equal(await app.run(`${button(sheet, "Save")}.disabled`), true, "nothing changed: nothing to save");
      assert.equal(await app.run(`${field(sheet, "API key")}.placeholder`), "Leave blank if none");
      assert.ok(await app.run(typeIn(field(sheet, "API key"), "sk-router-one")));
      await app.run(`${button(sheet, "Save")}.click()`);
      await app.until(`!${sheet}`, 15_000);
      assert.deepEqual((await app.run(sent("pill_router.update"))).at(-1), { key: "sk-router-one" });
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.pill_router?.has_key === true));
      await app.until(`${kv("API key")}?.querySelector('.u-set-v')?.textContent === 'Saved'`, 15_000);
      await app.run(`${button(dialog, "Change connection")}.click()`);
      await app.until(`!!${sheet} && !!${field(sheet, "New API key")}`);
      assert.equal(await app.run(`${field(sheet, "New API key")}.placeholder`), "Blank keeps current key");
      assert.ok(await app.run(typeIn(field(sheet, "Address"), "http://router.local:8317")));
      await app.until(`${fieldRow(sheet, "Address")}?.querySelector('.pr-why')?.textContent === ${J(NEAR)}`);
      assert.equal(await app.run(`${button(sheet, "Save")}.disabled`), true);
      assert.ok(await app.run(typeIn(field(sheet, "Address"), moved.url)));
      await app.until(`!${fieldRow(sheet, "Address")}.querySelector('.pr-why')`);
      const hints = `[...${sheet}.querySelectorAll('.pr-hint')].map((p) => p.textContent)`;
      assert.deepEqual(await app.run(hints), ["The saved key only goes to the current address. Paste the key again, or clear it, to move.", "Its models are listed again once the new address syncs."]);
      assert.equal(await app.run(`${button(sheet, "Save")}.disabled`), true, "a move with a key kept waits for the key");
      assert.ok(await app.run(typeIn(field(sheet, "New API key"), "sk-router-two")));
      await app.until(`!${button(sheet, "Save")}.disabled`);
      assert.deepEqual(await app.run(hints), ["Its models are listed again once the new address syncs."]);
      await app.run(`${button(sheet, "Save")}.click()`);
      await app.until(`!${sheet}`, 15_000);
      assert.deepEqual((await app.run(sent("pill_router.update"))).at(-1), { url: moved.url, key: "sk-router-two" });
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.pill_router?.url === moved.url));
      await app.until(`${kv("Address")}?.querySelector('.u-set-v')?.textContent === ${J(moved.url)} && !!${modelRow("gpt-6-sol")}`, 20_000);
      assert.ok(moved.seen.some((s) => s.authorization === "Bearer sk-router-two"), "the new address is sent its own key");
      assert.ok(!moved.seen.some((s) => s.authorization === "Bearer sk-router-one"), "the old key never goes to the new address");
      assert.ok(!J(rows(app.hub, "workspace")).includes("sk-router-"), "a key in the record");

      step("Key needed and Unreachable: a word in the header, why once, in Connection");
      const syncNow = async () => {
        const n = moved.seen.length;
        await app.run(`${button(`${kv("Connection")}`, "Sync now")}.click()`);
        assert.ok(await settle(() => moved.seen.length > n));
      };
      moved.mode = "key";
      await syncNow();
      await app.until(`(${headLine}) === 'Key needed' && (${connWords}) === 'pill-router turned this key down'`, 15_000);
      assert.equal(await app.run(`${dialog}.textContent.split('pill-router turned this key down').length - 1`), 1, "the cause said once");
      assert.equal(await app.run(`${kv("State")}.querySelector('.u-set-v').classList.contains('fault')`), true);
      moved.mode = "down";
      await syncNow();
      await app.until(`(${headLine}) === 'Unreachable' && (${connWords}) === "pill-router answered in a way the hub can't read"`, 15_000);
      assert.equal(await app.run(`${dialog}.textContent.split("pill-router answered in a way the hub can't read").length - 1`), 1, "the cause said once");
      assert.ok(!/\/v1\/|capabilities|answered 500/.test(await app.run(`${dialog}.textContent`)), "the hub's raw words on the page");
      moved.mode = "ok";
      await syncNow();
      await app.until(`(${headLine}) === '' && /^Synced/.test(${connWords})`, 15_000);
      assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash on pill-router's page");

      step("Codex: a third way in, pill-router");
      await back(app, "Models");
      await app.until(`!!${hnRow("Codex")}`);
      await app.run(`${hnRow("Codex")}.click()`);
      await app.until(`${title} === 'Codex'`);
      await app.until(`${segItems}.length === 3`);
      assert.deepEqual(await app.run(`${segItems}.map((b) => b.textContent.trim())`), ["Account", "API Provider", "pill-router"]);
      if (phone) assert.ok(await app.run(`${segItems}.every((b) => b.getBoundingClientRect().height >= 38)`), "segments 38px tall on a phone");
      authBase = (await app.run(sent("harness.set_auth"))).length;
      await app.run(`${segItem("pill-router")}.click()`);
      await app.until(`window.__sent.filter((c) => c.name === 'harness.set_auth').length > ${authBase}`);
      assert.deepEqual((await app.run(sent("harness.set_auth"))).slice(authBase), [{ harness: "codex", mode: "pill_router" }]);
      assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.mode === "pill_router"), J(rows(app.hub, "workspace")[0]?.routing));
      const prPanel = `document.querySelector('.us-page .hx-pr')`;
      await app.until(`${prPanel}?.querySelector('.pr-hm')?.textContent.includes('gpt-6-sol')`, 15_000);
      assert.equal(await app.run(`${prPanel}.querySelector('.pr-hm .u-set-v')?.textContent`), "1 model");
      assert.ok(!(await app.run(`${prPanel}.textContent`)).includes("claude-opus-5-5"), "a model pill-router doesn't serve Codex");
      assert.ok(!!(await app.run(button(prPanel, "Open pill-router settings"))));
      assert.equal(await app.run(`!!document.querySelector('.us-page .hx-off')`), false);

      step("moving Codex off pill-router says nothing false while the pick waits");
      await app.run(`${segItem("API Provider")}.click()`);
      await app.until(`${segItem("API Provider")}.getAttribute('aria-checked') === 'true' && !!document.querySelector('.us-page .hx-api')`);
      await sleep(600);
      assert.equal(await app.run(`!!document.querySelector('.us-page .hx-off')`), false, "a pill-router banner over the API picker");
      assert.equal((await app.run(sent("harness.set_auth"))).length, authBase + 1, "API with no provider picked sends nothing");
      await app.run(`${segItem("pill-router")}.click()`);
      await app.until(`!!${prPanel}`);
      assert.equal((await app.run(sent("harness.set_auth"))).length, authBase + 1, "back to where it runs: nothing sent");
      assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash on Codex's page");
      await back(app, "Models");
      await app.until(`${hnWords("Codex")} === 'pill-router'`, 15_000);

      step("OpenCode: its own Account, API Provider or pill-router, while pill-router is connected");
      await app.run(`${button(notInstalled("OpenCode"), "Install")}.click()`);
      await app.until(`!!${hnRow("OpenCode")}`, 20_000);
      await app.run(`${hnRow("OpenCode")}.click()`);
      await app.until(`${title} === 'OpenCode' && ${segItems}.length === 3`, 15_000);
      assert.deepEqual(await app.run(`${segItems}.map((b) => b.textContent.trim())`), ["Account", "API Provider", "pill-router"]);
      await back(app, "Models");

      step("Pi on pill-router's page: on it, and off it only where an API provider can take it");
      await app.run(`${button(notInstalled("Pi"), "Install")}.click()`);
      await app.until(`!!${hnRow("Pi")}`, 20_000);
      await openRouterPage(app);
      await app.until(`!!${hSwitch("pi")}`, 15_000);
      if ((await app.run(`${hSwitch("pi")}.getAttribute('aria-checked')`)) !== "true") {
        await app.run(`${hSwitch("pi")}.click()`);
        const piOn = await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.pi?.mode === "pill_router");
        assert.ok(piOn, `Pi on pill-router by its switch: ${J({ why: await app.run(`document.querySelector('.us-page .pr-harnesses .why')?.textContent ?? ''`), sent: (await app.run(sent("harness.set_auth"))).slice(-2), routing: rows(app.hub, "workspace")[0]?.routing, pi: rows(app.hub, "harness").find((h) => h.name === "pi") })}`);
        await app.until(`${hSwitch("pi")}.getAttribute('aria-checked') === 'true'`, 15_000);
      }
      const apiProviders = rows(app.hub, "account").filter((a) => a.kind === "key" && a.api && typeof a.api === "object");
      if (!apiProviders.length) {
        // No API provider can take Pi (its account is refused): it stays on, saying why, and nothing is sent.
        await app.until(`${hSwitch("pi")}.disabled === true`, 10_000);
        const hintId = await app.run(`${hSwitch("pi")}.getAttribute('aria-describedby')`);
        assert.ok(hintId, "the switch is described by its hint");
        assert.equal(await app.run(`document.getElementById(${J(hintId)})?.textContent`), "Add an API provider to switch off pill-router");
        const before = (await app.run(sent("harness.set_auth"))).length;
        await app.run(`${hSwitch("pi")}.click()`);
        await sleep(400);
        assert.equal((await app.run(sent("harness.set_auth"))).length, before, "nothing the hub would refuse is sent");
        assert.equal(await app.run(`${hSwitch("pi")}.getAttribute('aria-checked')`), "true");
      } else {
        const before = (await app.run(sent("harness.set_auth"))).length;
        await app.run(`${hSwitch("pi")}.click()`);
        await app.until(`window.__sent.filter((c) => c.name === 'harness.set_auth').length > ${before}`);
        const last = (await app.run(sent("harness.set_auth"))).at(-1);
        assert.equal(last.mode, "api", J(last));
        assert.ok(apiProviders.some((a) => a.name === last.provider), J(last));
        // The switch is off only once the move settles: until then it is disabled, and a click on it is lost.
        await app.until(`${hSwitch("pi")}.getAttribute('aria-checked') === 'false' && !${hSwitch("pi")}.disabled`, 15_000);
        await app.run(`${hSwitch("pi")}.click()`);
        assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.pi?.mode === "pill_router"));
      }
      await back(app, "Models");

      step("the model picker: Codex is offered what pill-router serves it, and nothing else");
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
      await app.run(RECORD);
      await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
      await openPicker(app, chipOf(".comp"), 20_000);
      // One harness's rows at a time (spec 5.4): Codex's own view.
      await showView(app, "Codex");
      await app.until(`(${shownRows}).length > 0`, 15_000);
      const codexRows = (await app.run(shownRows)).filter(([, h]) => h === "Codex").map(([n]) => n);
      assert.deepEqual(codexRows, ["gpt-6-sol"], "Codex's rows");
      await closePicker(app);

      step("disconnect: asked first, naming the harnesses on it; the keyboard goes back to Connect");
      await openHarnesses(app);
      await openRouterPage(app);
      await app.until(`!!${hSwitch("codex")}`, 15_000);
      const onIt = await app.run(`[...document.querySelectorAll('.us-page .pr-harnesses li')].filter((li) => li.querySelector('[role=switch]').getAttribute('aria-checked') === 'true').map((li) => li.querySelector('.u-row-n').textContent)`);
      assert.ok(onIt.includes("Codex") && onIt.includes("Pi"), J(onIt));
      await app.run(`${button(dialog, "Disconnect")}.click()`);
      const confirm = `document.querySelector('.pcf')`;
      await app.until(`!!${confirm}`);
      assert.match(await app.run(`${confirm}.textContent`), /Disconnect pill-router\?/);
      assert.match(await app.run(`${confirm}.textContent`), /These harnesses stop running until you choose another way in for each\. Its saved key is deleted from the hub\./);
      assert.deepEqual((await app.run(`[...${confirm}.querySelectorAll('.stp-g li')].map((l) => l.textContent)`)).sort(), [...onIt].sort());
      await app.run(`${button(confirm, "Disconnect")}.click()`);
      await app.until(`${title} === 'Models' && ${prWords} === 'Not connected'`, 20_000);
      assert.deepEqual(await app.run(sent("pill_router.disconnect")), [{}]);
      assert.ok(await settle(() => !rows(app.hub, "workspace")[0]?.pill_router));
      // The keyboard is not lost with the page that went: it is on the page Models (7.12: after a change of page the
      // focus is on the page's name; the card's Connect it went back to is retired).
      await app.until(`document.activeElement !== document.body && !!document.activeElement?.closest('.us-page')`, 5_000);
      // pill-router's page was written over as it went: Back from Models leaves Settings, never onto the page that went
      // to be sent on to Models again (N1 of #36130). Then Models again, as the steps below read it.
      await backLeavesModels(app);
      await openHarnesses(app);
      // Codex is not moved anywhere by itself: its row says it can't run until another way in is chosen.
      await app.until(`!!${hnRow("Codex")}?.querySelector('.u-set-v.fault')`, 15_000);
      // Its page says what is true: no API provider is set (never that one was removed).
      await app.run(`${hnRow("Codex")}.click()`);
      await app.until(`${title} === 'Codex'`);
      const codexOff = await app.until(`document.querySelector('.us-page .hx-off')?.textContent.trim()`, 15_000);
      assert.equal(codexOff, "No API provider is set. Choose a provider or switch to Account.");
      await back(app, "Models");
      await app.until(`${title} === 'Models' && !!${hnRow("OpenCode")}`, 15_000);
      // Disconnected, OpenCode (never on it) keeps its own Account and an API provider, and pill-router is offered no more.
      await app.run(`${hnRow("OpenCode")}.click()`);
      await app.until(`${title} === 'OpenCode'`);
      await sleep(300);
      assert.deepEqual(await app.run(`${segItems}.map((b) => b.textContent.trim())`), ["Account", "API Provider"], "pill-router offered while disconnected");
      assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash");
    } finally {
      await app.close();
      router.close();
      moved.close();
    }
  });
}
