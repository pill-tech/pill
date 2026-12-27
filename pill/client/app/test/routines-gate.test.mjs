// Routines' new parts (`feat:routines_ux_v2`, src/features.ts) on the real hub, in Chrome: the same walk on a hub that
// offers them and on one that does not. Offered: All projects on Home's list, Duplicate, the one-shot Test run, the next
// runs with the daily limit, and a form's changes asked about and kept. Not offered: none of them is drawn, a form keeps
// nothing, and the page's test is the one there was before (on test until it is resumed). What the redesign does for what
// every hub has is on both: the groups, the next run, a routine's band, Save and resume. Then one page, open all the
// while, as its hub stops offering them.
//
//   CHROME=… node --test test/routines-gate.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ON = { PILL_HUB_FEATURES: "routines_ux_v2" };
const OFF = { PILL_HUB_FEATURES: "-routines_ux_v2" };
const TYPED = "Half a thought nobody saved";

/** The app on a demo hub started with `env` more (features-live.test.mjs's own). */
async function appOn(t, env, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    return await openApp({ width: 1440, height: 900, hover: true, quiet: true, ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** The hands of the walk, on `app`. */
function hands(app) {
  const find = (words, within = "body") => `[...document.querySelectorAll(${J(`${within} :is(button, [role=menuitem], [role=radio])`)})].find((b) => b.getClientRects().length && (b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)}))`;
  const has = (words, within) => app.run(`!!(${find(words, within)})`);
  const press = async (words, within) => {
    await app.until(`!!(${find(words, within)})`, 15_000).catch(() => assert.fail(`nothing to press: ${words}`));
    await app.run(`(${find(words, within)}).click()`);
    await sleep(250);
  };
  const page = async (id, project = null) => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs"${id ? `, id: ${J(id)}` : ""} } })`);
    await app.until(id ? `location.hash.endsWith(${J(`/runs/${id}`)}) && !!document.querySelector('.main .rt-pg .rt-acts')` : `!!document.querySelector('.main .rt-listpg .rt-row')`, 20_000);
    await sleep(300);
  };
  /** The open menu's rows, then the menu closed. */
  const menu = async () => {
    await app.until(`[...document.querySelectorAll('[role=menuitem]')].some((x) => x.getClientRects().length)`, 10_000);
    const said = await app.run(`[...document.querySelectorAll('[role=menuitem]')].filter((x) => x.getClientRects().length).map((x) => x.textContent.trim())`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`![...document.querySelectorAll('[role=menuitem]')].some((x) => x.getClientRects().length)`, 10_000);
    return said;
  };
  const type = (field, v) => app.run(`(() => { const e = document.querySelector('.rt-formpg [data-field="${field}"] :is(textarea, input)'); e.focus(); e.value = ${J(v)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  const value = (field) => app.run(`document.querySelector('.rt-formpg [data-field="${field}"] :is(textarea, input)')?.value`);
  const edit = async (id) => {
    await page(id);
    await press("Edit", ".rt-pg");
    await app.until(`!!document.querySelector('.rt-formpg [data-field=says] textarea')`, 10_000);
  };
  const names = () => app.run(`[...document.querySelectorAll('.main .rt-listpg .rn')].map((n) => n.textContent)`);
  return { has, press, page, menu, type, value, edit, names };
}

/** A routine at Home and one in a project, each on, every day, at most 24 runs a day. */
function seed(app) {
  const project = app.world.projects[0];
  const make = (scope, name) => {
    const id = cmd(app.hub, "routine.create", { scope, name, when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } }, settings: { ends: { kind: "never" }, limits: { per_day: 24 } } }).result.output.row.id;
    if (rows(app.hub, "routine").find((r) => r.id === id).state !== "on") cmd(app.hub, "routine.turn_on", { routine: id });
    return id;
  };
  return { project, home: make({ kind: "workspace" }, "Gate at Home"), there: make({ kind: "project", project }, "Gate in a project") };
}

const offered = `(__pill.the().status.features ?? []).includes("feat:routines_ux_v2")`;

for (const [name, env, on] of [
  ["a hub that offers Routines' new parts draws each of the five", ON, true],
  ["a hub that does not offers none of them, keeps nothing, and has the test there was before", OFF, false],
  ["a Stable hub told nothing is one that offers them", {}, true],
]) {
  test(name, { skip: !process.env.CHROME && "CHROME is not set", timeout: 300_000 }, async (t) => {
    const app = await appOn(t, env);
    t.after(() => app.close());
    const h = hands(app);
    await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true", 30_000);
    assert.equal(await app.run(offered), on);
    const { home, there, project } = seed(app);
    const of = (id) => rows(app.hub, "routine").find((r) => r.id === id);
    await app.run(`(() => { const p = __pill.the(); const o = p.send; window.__sent = []; p.send = function (n, a, x) { if (String(n).startsWith('routine.')) window.__sent.push(n); return o.call(p, n, a, x); }; return true; })()`);
    const sent = () => app.run("window.__sent.splice(0)");

    // Home's list opens on Home's own; every project's is a choice only where it is offered.
    await h.page();
    await app.until(`[...document.querySelectorAll('.main .rt-listpg .rn')].some((n) => n.textContent === 'Gate at Home')`, 10_000);
    assert.ok(!(await h.names()).includes("Gate in a project"), "Home's own first");
    assert.equal(await h.has("All projects", ".rt-listpg"), on, "All projects");
    if (on) {
      await h.press("All projects", ".rt-listpg");
      await app.until(`[...document.querySelectorAll('.main .rt-listpg .rn')].some((n) => n.textContent === 'Gate in a project')`, 10_000);
      await h.press("Home", ".rt-listpg .rt-tools");
      assert.ok(!(await h.names()).includes("Gate in a project"));
    }
    assert.ok(await app.run(`!!document.querySelector('.rt-grp[data-group=on]') && /Next run/.test(document.querySelector('.rt-head').textContent)`), "the groups and the next run are every hub's");

    // A row's menu, from its button and from a right click; a routine's own.
    const row = on ? ["Run now", "Pause", "Edit", "Duplicate", "Test run", "Remove routine"] : ["Run now", "Pause", "Edit", "Remove routine"];
    await h.press("Actions for Gate at Home");
    assert.deepEqual(await h.menu(), row, "a row's menu");
    await app.run(`(() => { const a = [...document.querySelectorAll('.main .rt-row')].find((x) => x.querySelector('.rn').textContent === 'Gate at Home'); const b = a.getBoundingClientRect(); a.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: b.x + 40, clientY: b.y + 10 })); return true; })()`);
    assert.deepEqual(await h.menu(), row, "a right click's");
    await h.page(home);
    await h.press("More", ".rt-pg");
    assert.deepEqual(await h.menu(), on ? ["Duplicate", "Test run", "Remove routine"] : ["Test without running", "Remove routine"], "its page's menu");
    assert.ok(await app.run(`!!document.querySelector('.rt-pg .rt-band')`), "the band is every hub's");

    // The test: a sheet that asks first, or the one there was: on test at once, no run, until it is resumed.
    await sent();
    await h.press("More", ".rt-pg");
    await h.press(on ? "Test run" : "Test without running");
    await sleep(700);
    assert.equal(await app.run(`!!document.querySelector('.rt-test .rt-test-go')`), on, "the sheet");
    assert.deepEqual(await sent(), on ? [] : ["routine.test"]);
    assert.equal(of(home).state, on ? "on" : "test");
    if (on) await h.press("Cancel", ".rt-test");
    else {
      await h.press("Resume", ".rt-trouble");
      await app.until(`!document.querySelector('.rt-trouble')`, 10_000);
      assert.deepEqual(rows(app.hub, "run").filter((r) => r.routine === home), [], "nothing ran");
    }

    // The form: what its schedule comes to, and the limit that would cut it short.
    await h.edit(home);
    await h.type("every", "15 minutes");
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.rt-formpg .rt-prev')`), on, "the next runs");
    assert.equal(await app.run(`/96 runs a day|Raise limit/.test(document.querySelector('.rt-formpg').textContent)`), on, "the daily limit");
    if (on) {
      const said = () => app.run(`(document.querySelector('.rt-formpg .rt-prev').textContent.match(/runs a day/gi) ?? []).length`);
      assert.equal(await said(), 1, "how many a day, once: beside the limit");
      await h.press("Raise limit to 96", ".rt-formpg");
      assert.equal(await h.value("perDay"), "96");
      assert.equal(await said(), 1, "and once with room for them");
    }
    assert.ok(await h.has("6 h", ".rt-formpg"), "the usual intervals are every hub's");

    // Its changes: asked about at Cancel and kept when left another way, or let go of as before.
    await h.type("says", TYPED);
    await h.press("Cancel", ".rt-formpg");
    assert.equal(await h.has("Keep editing"), on, "Cancel asks");
    if (on) await h.press("Discard");
    await app.until(`!document.querySelector('.rt-formpg')`, 10_000);
    await h.edit(home);
    assert.equal(await h.value("says"), "Go.");
    await h.type("says", TYPED);
    await h.page();
    await h.edit(home);
    assert.equal(await app.run(`!!document.querySelector('.rt-formpg .rt-kept')`), on, "restored");
    assert.equal(await h.value("says"), on ? TYPED : "Go.");
    assert.equal(await app.run(`JSON.stringify({ ...localStorage, ...sessionStorage }).includes(${J(TYPED)})`), false, "nothing of it is written to the device");
    assert.equal(of(home).does.text, "Go.");
    assert.deepEqual((await sent()).filter((n) => n !== "routine.turn_on"), [], "and nothing of it was sent");

    // A paused one is saved and resumed in one press, on every hub.
    cmd(app.hub, "routine.turn_off", { routine: there });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(there)} } })`);
    await app.until(`location.hash.endsWith(${J(`/runs/${there}`)}) && !!document.querySelector('.main .rt-pg .rt-acts')`, 20_000);
    await h.press("Edit", ".rt-pg");
    await h.press("Save and resume", ".rt-formpg");
    await app.until(`!document.querySelector('.rt-formpg')`, 10_000);
    for (let i = 0; i < 40 && of(there).state !== "on"; i++) await sleep(150);
    assert.equal(of(there).state, "on");
  });
}

test("a page left open follows its hub: no longer offered, All projects goes back to Home's own and what a form kept is not read", { skip: !process.env.CHROME && "CHROME is not set", timeout: 300_000 }, async (t) => {
  const app = await appOn(t, ON, { restartable: true });
  t.after(() => app.close());
  const h = hands(app);
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && ${offered}`, 30_000);
  const { home } = seed(app);
  await app.run("(window.__samePage = true)");
  await h.edit(home);
  await h.type("says", TYPED);
  await h.page();
  await h.press("All projects", ".rt-listpg");
  await app.until(`[...document.querySelectorAll('.main .rt-listpg .rn')].some((n) => n.textContent === 'Gate in a project')`, 10_000);
  await app.restartHub("0.1.1+abc123", OFF);
  await app.until(`__pill.the().status.caughtUp === true && !${offered}`, 40_000);
  await app.until(`![...document.querySelectorAll('.main .rt-listpg .rn')].some((n) => n.textContent === 'Gate in a project')`, 20_000);
  assert.equal(await h.has("All projects", ".rt-listpg"), false);
  await h.edit(home);
  assert.equal(await h.value("says"), "Go.");
  assert.equal(await app.run(`!!document.querySelector('.rt-formpg .rt-kept')`), false);
  assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");
});

test("the same hub stops offering them and offers them again, the app on another screen all the while: nothing kept from before is there", { skip: !process.env.CHROME && "CHROME is not set", timeout: 300_000 }, async (t) => {
  const app = await appOn(t, ON, { restartable: true });
  t.after(() => app.close());
  const h = hands(app);
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && ${offered}`, 30_000);
  const { home } = seed(app);
  await app.run("(window.__samePage = true)");
  await h.edit(home);
  await h.type("says", TYPED);
  await h.page();
  await h.press("All projects", ".rt-listpg");
  const there = `[...document.querySelectorAll('.main .rt-listpg .rn')].some((n) => n.textContent === 'Gate in a project')`;
  await app.until(there, 10_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!document.querySelector('.main .rt-host')`, 10_000);
  await app.restartHub("0.1.1+abc123", OFF);
  await app.until(`__pill.the().status.caughtUp === true && !${offered}`, 40_000);
  await app.restartHub("0.1.1+abc123", ON);
  await app.until(`__pill.the().status.caughtUp === true && ${offered}`, 40_000);
  await h.page();
  await app.until(`!!(document.querySelector('.main .rt-listpg .rt-tools'))`, 10_000);
  assert.equal(await h.has("All projects", ".rt-listpg"), true, "offered again");
  assert.equal(await app.run(there), false, "and on Home's own");
  await h.edit(home);
  assert.equal(await h.value("says"), "Go.");
  assert.equal(await app.run(`!!document.querySelector('.rt-formpg .rt-kept')`), false);
  assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");
});
