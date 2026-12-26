// The source of a role's model in the redesigned Roles (`feat:roles_ux_v2`), against a real hub on several sources
// (multi-source-seed.mjs). Where several are offered (`multi_source_harnesses`): the list's row, the role's page and the
// sheet each pick it in the one model picker, a change of anything else says nothing of it, and a copy starts on the
// role's own and is made on the one picked. Where they are not (the default): no picker says one, the role's page says it
// as a fact, and it is left as it is. Roles as it was: multi-source-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { chipOf, closePicker, isOpen, openPicker, search, setEffort } from "./model-picker-ui.mjs";
import { FULL, SONNET, seedSources, startRouter } from "./multi-source-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const PIN = "api:OpenRouter";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const chrome = { skip: !process.env.CHROME && "CHROME is not set", timeout: 300_000 };

/** The app on a workspace on several sources, its first project's Tester on OpenRouter and its Roles open. */
async function start(t, features, sources = FULL) {
  const router = await startRouter();
  t.signal.addEventListener("abort", router.close, { once: true });
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal }).finally(() => delete process.env.PILL_DEMO_HUB_ENV);
  const cli = (...args) => JSON.parse(execFileSync(HUB, [...args, "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 30_000 }).toString());
  const cmd = (name, args) => {
    const got = cli("cmd", name, J(args));
    assert.notEqual(got.ok, false, `${name}: ${J(got).slice(0, 400)}`);
    return got;
  };
  const rows = (kind) => cli("get", "rows", J({ kind })).result.map((r) => r.row);
  const eventually = async (ok, what, ms = 20_000) => {
    for (const end = Date.now() + ms; ; await wait(150)) {
      const got = ok();
      if (got) return got;
      assert.ok(Date.now() < end, `not in time: ${typeof what === "function" ? what() : what}`);
    }
  };
  await seedSources({ cmd, rows, synced: (ok) => eventually(ok, "pill-router's models"), url: router.url });
  cmd("harness.set_sources", sources);
  const project = app.world.projects[0];
  const role = (name = "Tester") => rows("role").find((r) => r.name === name && r.scope?.project === project);
  cmd("role.update", { role: role().id, model: SONNET, harness: "opencode", source: PIN });
  await app.until(`Object.keys(__pill.the().row('harness', 'opencode') ?? {}).length > 0`, 15_000);
  // Each command is noted; one named in `held` goes, and is answered on the page, only when let go.
  await app.run(`(() => {
    const p = __pill.the(), send = p.send.bind(p);
    window.__sent = []; window.__held = null;
    p.send = (n, a, x) => {
      window.__sent.push([n, a]);
      if (!window.__held) return send(n, a, x);
      const free = new Promise((res) => window.__held.push(res));
      return { id: '', answer: free.then(() => send(n, a, x).answer) };
    };
    return true;
  })()`);
  const sent = (name) => app.run(`window.__sent.filter(([n]) => n === ${J(name)}).map(([, a]) => a)`);
  const list = `#/p/${encodeURIComponent(project)}/roles`;
  const card = (name) => `[...document.querySelectorAll('.rlp .rxc')].find((li) => li.querySelector('.rxh > b')?.textContent === ${J(name)})`;
  const openList = async () => {
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`!!(${card("Tester")})?.querySelector('.u-mp-chip')`, 20_000);
  };
  const openRole = async (name) => {
    await app.run(`location.hash = ${J(`${list}/${role(name).id}`)}`);
    await app.until(`document.querySelector('.rlp .rp-name')?.textContent.trim() === ${J(name)} && !!document.querySelector('.rlp .rp .u-mp-chip')`, 20_000);
  };
  const duplicate = async () => {
    await app.run(`(${card("Tester")}).querySelector('[aria-label="More for Tester"]').click()`);
    const item = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === 'Duplicate')`;
    await app.until(`!!${item}`);
    await app.run(`${item}.click()`);
    await app.until(`document.querySelector('.rl-sh input.u-input')?.value === 'Tester copy'`, 10_000);
  };
  const add = async () => {
    await app.run(`[...document.querySelectorAll('.rl-sh button')].find((b) => b.textContent.trim() === 'Add role').click()`);
  };
  await openList();
  const close = async () => (router.close(), app.close());
  return { app, cmd, rows, role, eventually, sent, card, openList, openRole, duplicate, add, close };
}

const ROW = (card) => `(${card}).querySelector('.rxm .u-mp-chip')`;
const PAGE = chipOf(".rlp .rp .rxm");
const SHEET = chipOf(".rl-sh .rxm");
/** The source a chip says; "" where it says none. */
const saidBy = (chip) => `(${chip}?.querySelector('.u-mp-chip-src')?.textContent ?? '')`;
/** The source each chosen row says, in the open picker. */
const chosen = `[...document.querySelectorAll('.u-mp-row')].filter((r) => r.querySelector('.u-mp-pick')?.getAttribute('aria-current') === 'true').map((r) => r.querySelector('.u-mp-src')?.textContent ?? '')`;
/** The facts said in `scope`, by name. */
const facts = (scope) => `[...document.querySelectorAll('${scope} .rp-l')].filter((l) => l.querySelector('.rp-fact')).map((l) => [l.querySelector('.rp-n').textContent.trim(), l.querySelector('.rp-fact').textContent.trim()])`;
const shut = async (app) => (await app.run(isOpen)) && closePicker(app);
/** The rows that run the model under OpenCode, in the open picker: one for each source it may be picked on. */
const ways = `[...document.querySelectorAll('.u-mp-row')].filter((r) => (r.querySelector('.u-mp-pick').getAttribute('aria-label') ?? '').startsWith('Claude Sonnet 4.6, OpenCode')).length`;
async function pickSource(app, source) {
  await search(app, SONNET);
  const row = `[...document.querySelectorAll('.u-mp-row')].find((r) => r.querySelector('.u-mp-src')?.textContent === ${J(source)} && (r.querySelector('.u-mp-pick').getAttribute('aria-label') ?? '').includes('OpenCode'))`;
  await app.until(`!!${row}`, 10_000);
  await app.run(`${row}.querySelector('.u-mp-pick').click()`);
}

test("offered: a role's source is picked in its model picker, on the list, its page and a copy", chrome, async (t) => {
  const at = await start(t, "multi_source_harnesses,roles_ux_v2");
  const { app, cmd, role, eventually, sent, card, openList, openRole, duplicate, add } = at;
  try {
    step("the row's chip says it, the open picker lights its row, and an effort alone says nothing of it");
    await app.until(`${saidBy(ROW(card("Tester")))} === 'OpenRouter'`, 10_000);
    await openPicker(app, ROW(card("Tester")));
    assert.deepEqual(await app.run(chosen), ["OpenRouter"]);
    await setEffort(app, "High");
    await eventually(() => role().effort === "high", "the effort kept");
    await shut(app);
    assert.equal(role().source, PIN);
    assert.deepEqual((await sent("role.update")).map((a) => "source" in a), [false]);

    step("another one picked on the row is the role's, and its page says it on the chip, never again as a fact");
    await openPicker(app, ROW(card("Tester")));
    await pickSource(app, "pill-router");
    await eventually(() => role().source === "pill_router", () => `the source picked: ${role().source}`);
    await shut(app);
    assert.equal(role().effort, "high");
    await openRole("Tester");
    await app.until(`${saidBy(PAGE)} === 'pill-router'`, 10_000);
    assert.deepEqual((await app.run(facts(".rlp .rp"))).filter(([k]) => k === "Source"), []);

    step("picked on the page, then gone back to before the hub has answered: the one picked last holds");
    await app.run(`(window.__sent = [], window.__held = [], true)`);
    await openPicker(app, PAGE);
    await pickSource(app, "OpenRouter");
    await app.until(`window.__sent.length === 1`);
    await pickSource(app, "pill-router");
    await app.until(`window.__sent.length === 2`);
    await app.run(`(() => { const held = window.__held; window.__held = null; held[0](); setTimeout(() => held[1](), 400); return true; })()`);
    await wait(1_500);
    assert.deepEqual((await sent("role.update")).map((a) => a.source), [PIN, "pill_router"]);
    await eventually(() => role().source === "pill_router", () => `the last one picked: ${role().source}`);
    await shut(app);

    step("a copy starts on the role's own source, and is made on the one picked in its sheet; the role keeps its own");
    await openList();
    await duplicate();
    await app.until(`${saidBy(SHEET)} === 'pill-router'`, 10_000);
    assert.deepEqual((await app.run(facts(".rl-sh"))).filter(([k]) => k === "Source"), []);
    await openPicker(app, SHEET);
    await pickSource(app, "OpenRouter");
    await shut(app);
    await app.until(`${saidBy(SHEET)} === 'OpenRouter'`, 10_000);
    await add();
    await eventually(() => role("Tester copy"), "the copy made");
    assert.deepEqual([role("Tester copy").source, role().source], [PIN, "pill_router"]);
    cmd("role.remove", { role: role("Tester copy").id });

    step("with nothing picked, the copy's is the role's own");
    await app.until(`!(${card("Tester copy")}) && !document.querySelector('.rl-sh')`, 10_000);
    await duplicate();
    await add();
    await eventually(() => role("Tester copy"), "the copy made");
    assert.equal(role("Tester copy").source, "pill_router");
    cmd("role.remove", { role: role("Tester copy").id });

    // OpenCode's own account is not signed in on the demo, so with pill-router off OpenRouter alone runs the model: one
    // source needs no word on the chip.
    step("on a source since switched off, the role keeps it, and a copy is made on none rather than refused");
    cmd("harness.set_sources", { ...FULL, pill_router: false });
    await app.until(`!(${card("Tester copy")}) && !document.querySelector('.rl-sh') && ${saidBy(ROW(card("Tester")))} === ''`, 20_000);
    assert.equal(role().source, "pill_router", "the hub keeps it");
    await duplicate();
    await add();
    await eventually(() => role("Tester copy"), "the copy made, not refused");
    assert.ok(!role("Tester copy").source, `left to the hub: ${role("Tester copy").source}`);
  } finally {
    await at.close();
  }
});

test("not offered: no picker says a source, the role's page says it as a fact, and a copy takes it along", chrome, async (t) => {
  // Its one auth is the first of the sources there: with no account signed in on the demo, pill-router's.
  const at = await start(t, "roles_ux_v2", { ...FULL, account: false });
  const { app, role, eventually, sent, card, openList, openRole, duplicate, add } = at;
  try {
    step("the list's row and its picker name none: one row a model");
    assert.equal(await app.run(saidBy(ROW(card("Tester")))), "");
    await openPicker(app, ROW(card("Tester")));
    await search(app, SONNET);
    await app.until(`${ways} > 0`, 10_000);
    assert.equal(await app.run(ways), 1);
    await setEffort(app, "High");
    await eventually(() => role().effort === "high", "the effort kept");
    await shut(app);
    assert.equal(role().source, PIN);
    for (const a of await sent("role.update")) assert.ok(!("source" in a), J(a));

    step("its page says it, as a fact of its engine");
    await openRole("Tester");
    assert.equal(await app.run(saidBy(PAGE)), "");
    assert.deepEqual((await app.run(facts(".rlp .rp"))).filter(([k]) => k === "Source"), [["Source", "OpenRouter"]]);

    step("a copy says it takes it along, and does");
    await openList();
    await duplicate();
    assert.equal(await app.run(saidBy(SHEET)), "");
    assert.deepEqual((await app.run(facts(".rl-sh"))).filter(([k]) => k === "Source"), [["Source", "OpenRouter"]]);
    await add();
    await eventually(() => role("Tester copy"), "the copy made");
    assert.equal(role("Tester copy").source, PIN);
  } finally {
    await at.close();
  }
});
