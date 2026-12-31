// The source of a model on a harness on several (OpenCode), against a real hub, where one is there already: a thread and
// a role on OpenRouter, the last of the three sources that run the model. The chip and the picker say that source; an
// effort changed says nothing of it, so the hub keeps it, whether several sources are offered or not (the default); one
// picked while a turn runs waits, and an effort picked after it does not lose it; `/model` opens the same picker; a role
// on a source since switched off is still edited. A new project's roles take theirs as it is made, and the setup guide
// (as it was, and the rebuilt one) puts pill-router beside OpenCode's own account, switches its API providers one at a
// time, and on a hub of one source a harness moves from one API provider to another. On a harness's page a model switched
// off stays where it is, off, until the page is left. A picker opened on a fresh load whose accounts come last, after
// pill-router's models are there to list, waits for them and has every source.
// One opened before the hub's first welcome shows the kept rows at once, and every source in place as the welcome comes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { LAYER, signedOpenCode } from "./account-layer.mjs";
import { MP, chipOf, closePicker, isOpen, openPicker, search, setEffort, settle } from "./model-picker-ui.mjs";
import { FULL, SONNET, seedSources, startRouter } from "./multi-source-seed.mjs";
import { TEAM } from "./np-team.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const PIN = "api:OpenRouter";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`- ${what}`);

/** The app on a workspace on several sources, for the test `t`; `features`: what its hub offers by name, nothing by default. */
async function start(t, features = "") {
  const router = await startRouter();
  // As the app is stopped with a test timed out (`signal`), so is what it routes through: no `finally` of its runs.
  t.signal.addEventListener("abort", router.close, { once: true });
  // Roles as it was is what is read here: drawn only on a hub that does not offer the redesigned one.
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: [features, "-roles_ux_v2"].filter(Boolean).join(",") });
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
  await app.until(`Object.keys(__pill.the().row('harness', 'opencode') ?? {}).length > 0`, 15_000);
  await app.run(`(() => { const p = __pill.the(), send = p.send.bind(p); window.__sent = []; p.send = (n, a, x) => (window.__sent.push([n, a]), send(n, a, x)); return true; })()`);
  const sent = (name) => app.run(`window.__sent.filter(([n]) => n === ${J(name)}).map(([, a]) => a)`);
  const close = async () => (router.close(), app.close());
  return { app, cmd, rows, eventually, sent, close };
}

const chipSource = (scope) => `(document.querySelector('${scope} .u-mp-chip-src')?.textContent ?? '')`;
/** The source each chosen row says, in the open picker. */
const chosen = `[...document.querySelectorAll('.u-mp-row')].filter((r) => r.querySelector('.u-mp-pick')?.getAttribute('aria-current') === 'true').map((r) => r.querySelector('.u-mp-src')?.textContent ?? '')`;
const shut = async (app) => (await app.run(isOpen)) && closePicker(app);
/** Presses the model's row on the source named. */
async function pickSource(app, source) {
  await search(app, SONNET);
  const row = `[...document.querySelectorAll('.u-mp-row')].find((r) => r.querySelector('.u-mp-src')?.textContent === ${J(source)} && (r.querySelector('.u-mp-pick').getAttribute('aria-label') ?? '').includes('OpenCode'))`;
  await app.until(`!!${row}`, 10_000);
  await app.run(`${row}.querySelector('.u-mp-pick').click()`);
}

/**
 * OpenCode's sources where they are not offered: its one auth there is the first of them, and no account is signed in on
 * the demo, so pill-router leads, which runs the model.
 */
const LED = { ...FULL, account: false };

/** A thread on OpenRouter, open on the page. */
async function thread({ app, rows, eventually }) {
  const made = await app.run(`__pill.the().send("thread.create", ${J({ project: null, title: "On OpenRouter", model: SONNET, harness: "opencode", source: PIN })}).answer`);
  assert.ok(made.ok, J(made));
  const id = made.output.row.id;
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`!!document.querySelector('.cmp:not([data-parked] *) .u-mp-chip')`, 20_000);
  const row = () => rows("thread").find((r) => r.id === id);
  await eventually(() => row()?.source === PIN, "the thread on its source");
  return { id, row };
}

test("a thread on another source than the first says it, and keeps it through an effort; /model changes it", async (t) => {
  const at = await start(t, "multi_source_harnesses,composer_superpowers");
  const { app, eventually, sent } = at;
  try {
    const { row } = await thread(at);
    step("its chip and its row are OpenRouter's");
    await app.until(`${chipSource(".cmp")} === 'OpenRouter'`, 10_000);
    await openPicker(app, chipOf(".cmp"));
    assert.deepEqual(await app.run(chosen), ["OpenRouter"]);

    step("an effort alone");
    await setEffort(app, "High");
    await eventually(() => row()?.effort === "high", "the effort kept");
    await shut(app);
    assert.equal(row().source, PIN);
    assert.deepEqual((await sent("thread.handoff")).map((a) => "source" in a), [false], "nothing said of the source");
    assert.equal(await app.run(chipSource(".cmp")), "OpenRouter");

    step("/model opens the same picker, on the same row; another source picked there is the thread's");
    await app.run(`document.querySelector('.comp:not([data-parked] *) #msg').focus()`);
    await app.send("Input.insertText", { text: "/model" });
    await app.until(`!!document.querySelector('[data-slot=trigger-menu-content]')`, 10_000);
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await app.until(isOpen, 10_000);
    assert.deepEqual(await app.run(chosen), ["OpenRouter"]);
    await pickSource(app, "pill-router");
    await eventually(() => row()?.source === "pill_router", "the source picked");
    assert.equal(row().effort, "high");
    await shut(app);
    await app.until(`${chipSource(".cmp")} === 'pill-router'`, 10_000);
  } finally {
    await at.close();
  }
});

test("a source picked for a thread on the workspace's default model is the one it runs on", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, cmd, rows, eventually } = at;
  try {
    cmd("workspace.set_default_model", { model: SONNET, harness: "opencode" });
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "On the default" }).answer`);
    assert.ok(made.ok, J(made));
    const id = made.output.row.id;
    const row = () => rows("thread").find((r) => r.id === id);
    assert.equal(row().chosen ?? false, false);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await openPicker(app, chipOf(".cmp"), 20_000);
    await pickSource(app, "OpenRouter");
    await eventually(() => row()?.source === PIN && row()?.chosen === true, () => `the thread's own: ${J(row())}`);
    await shut(app);
    await app.until(`${chipSource(".cmp")} === 'OpenRouter'`, 10_000);
  } finally {
    await at.close();
  }
});

test("a source picked while a turn runs waits, an effort after it keeps it, and it is the thread's once the turn ends", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, eventually, sent } = at;
  try {
    const { id, row } = await thread(at);
    await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: "show me live work" }).answer`);
    await app.until(`__pill.the().row('thread', ${J(id)})?.state === 'running'`, 20_000);
    const note = `(document.querySelector('.cmp:not([data-parked] *)')?.innerText ?? '').includes('Source changes after this turn')`;
    await openPicker(app, chipOf(".cmp"));
    await pickSource(app, "pill-router");
    await app.until(note, 5_000);
    await setEffort(app, "High");
    await shut(app);
    assert.equal(await app.run(note), true, "still said");
    assert.equal(await app.run(chipSource(".cmp")), "pill-router");
    assert.deepEqual([row().source, await sent("thread.handoff")], [PIN, []], "nothing moved under the turn");
    await eventually(() => row()?.source === "pill_router" && row()?.effort === "high", () => `handed off once it ended: ${J([row()?.state, row()?.source, row()?.effort])}`, 60_000);
  } finally {
    await at.close();
  }
});

/** A role on OpenRouter, its page open: Tester, of the first project. */
async function role({ app, cmd, rows }) {
  const project = app.world.projects[0];
  const row = () => rows("role").find((r) => r.name === "Tester" && r.scope?.project === project);
  cmd("role.update", { role: row().id, model: SONNET, harness: "opencode", source: PIN });
  await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
  const card = `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === 'Tester')`;
  await app.until(`!!(${card})?.querySelector('.u-mp-chip')`, 20_000);
  return { row, card, chip: `(${card}).querySelector('.u-mp-chip')` };
}
/** Changes when to use it, in its sheet, and saves. */
async function editText(app, card, words) {
  await app.run(`(${card}).querySelector('[aria-label="Edit Tester"]').click()`);
  await app.until(`!!document.querySelector('.rl-sh textarea')`, 10_000);
  await app.run(`(() => { const t = document.querySelector('.rl-sh textarea'); t.value = ${J(words)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await app.run(`[...document.querySelectorAll('.rl-sh .u-sheet-f button')].at(-1).click()`);
  await app.until(`!document.querySelector('.rl-sh')`, 10_000);
}

for (const [offered, features] of [[true, "multi_source_harnesses"], [false, ""]]) {
  test(`${offered ? "offered" : "not offered"}: a role keeps its source through an effort and an edit of its words`, async (t) => {
    const at = await start(t, features);
    const { app, cmd, eventually, sent } = at;
    const on = offered ? FULL : LED;
    try {
      cmd("harness.set_sources", on);
      const { row, card, chip } = await role(at);
      if (offered) await app.until(`(${chip}).querySelector('.u-mp-chip-src')?.textContent === 'OpenRouter'`, 10_000);
      await openPicker(app, chip);
      if (offered) assert.deepEqual(await app.run(chosen), ["OpenRouter"]);
      await setEffort(app, "High");
      await eventually(() => row().effort === "high", "the effort kept");
      await shut(app);
      assert.equal(row().source, PIN);
      await editText(app, card, "Runs the tests");
      await eventually(() => row().text === "Runs the tests", "the words kept");
      assert.equal(row().source, PIN);
      step("on a source since switched off, it is still edited");
      cmd("harness.set_sources", { ...on, providers: ["Acme Router"] });
      assert.equal(row().source, PIN, "the hub keeps it");
      await wait(500);
      await editText(app, card, "Runs every test");
      await eventually(() => row().text === "Runs every test", "saved");
      assert.equal(row().source, PIN);
      for (const a of await sent("role.update")) assert.ok(!("source" in a) && !(a.clear ?? []).includes("source"), J(a));
    } finally {
      await at.close();
    }
  });
}

test("offered: a role's source picked, then its own gone back to before the hub has answered: both are said, and its own holds", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, cmd, eventually, sent } = at;
  try {
    cmd("harness.set_sources", FULL);
    const { row, chip } = await role(at);
    const said = `(${chip}).querySelector('.u-mp-chip-src')?.textContent`;
    await app.until(`${said} === 'OpenRouter'`, 10_000);
    await app.run(`(() => { const p = __pill.the(), o = p.send; window.__held = []; p.send = (n, a, x) => { if (n !== 'role.update') return o(n, a, x); const free = new Promise((res) => window.__held.push(res)); return { id: '', answer: free.then(() => o(n, a, x).answer) }; }; return true; })()`);
    await openPicker(app, chip);
    await pickSource(app, "pill-router");
    await app.until(`window.__held.length === 1 && ${said} === 'pill-router'`, 10_000);
    await pickSource(app, "OpenRouter");
    await app.until(`window.__held.length === 2 && ${said} === 'OpenRouter'`, 10_000);
    await shut(app);
    await app.run(`(window.__held[0](), true)`);
    await eventually(() => row().source === "pill_router", "the first pick taken");
    await wait(600);
    assert.equal(await app.run(said), "OpenRouter", "the first pick's row never shows over the second");
    await app.run(`(window.__held[1](), true)`);
    await eventually(() => row().source === PIN, () => `its own again: ${row().source}`);
    assert.deepEqual((await sent("role.update")).map((a) => a.source), ["pill_router", PIN]);
  } finally {
    await at.close();
  }
});

test("not offered: an effort leaves a thread's source as it is, and its chip says none", async (t) => {
  const at = await start(t);
  const { app, cmd, eventually, sent } = at;
  try {
    cmd("harness.set_sources", LED);
    const { row } = await thread(at);
    assert.equal(await app.run(chipSource(".cmp")), "");
    await openPicker(app, chipOf(".cmp"));
    await setEffort(app, "High");
    await eventually(() => row()?.effort === "high", "the effort kept");
    await shut(app);
    assert.equal(row().source, PIN);
    for (const a of await sent("thread.handoff")) assert.ok(!("source" in a), J(a));
  } finally {
    await at.close();
  }
});

test("a new project's roles are made on the sources picked for them", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, rows, eventually, sent } = at;
  try {
    await app.run(`location.hash = '#/settings/projects/add'`);
    const hive = `document.querySelector('.np-role[data-role=hive] .u-mp-chip')`;
    await app.until(`${TEAM} && !!${hive}`, 20_000);
    await openPicker(app, hive, 20_000);
    await pickSource(app, "OpenRouter");
    await shut(app);
    await app.run(`(() => { const i = document.querySelector('.np-name'); i.value = 'On sources'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.until(`document.querySelector('.np-create')?.getAttribute('aria-disabled') !== 'true' && !document.querySelector('.np-create')?.disabled`, 10_000);
    await app.run(`document.querySelector('.np-create').click()`);
    const project = await eventually(() => rows("project").find((p) => p.name === "On sources"), "the project");
    const [args] = await sent("project.create");
    assert.equal(args.hive.source, PIN, J(args));
    assert.ok(!("source" in (args.workhorse ?? {})), J(args));
    assert.equal(rows("role").find((r) => r.scope?.project === project.id && r.project_role === "hive").source, PIN);
    assert.deepEqual((await sent("role.update")).filter((a) => "source" in a), [], "nothing sent after it");
  } finally {
    await at.close();
  }
});

for (const [guide, rebuilt] of [["the guide", false], ["the rebuilt guide", true]]) {
  const features = `multi_source_harnesses${rebuilt ? "" : ",-onboarding_flow"}`;

  test(`${guide} puts pill-router beside OpenCode's own account, never in its place`, async (t) => {
    const at = await start(t, features);
    const { app, cmd, eventually, rows } = at;
    try {
      cmd("harness.set_auth", { harness: "opencode", mode: "account" });
      await eventually(() => !rows("workspace")[0].routing.harness_sources?.opencode, "OpenCode on its account alone");
      await app.run(LAYER);
      await app.run(`(window.__shot.account("opencode", ${J(signedOpenCode(true))}), true)`);
      await app.run(`location.hash = '#/onboarding/harnesses'`);
      // The rebuilt one has it over its list once it is connected; the other under Advanced.
      const advanced = `document.querySelector('.onb .onb-adv > .onb-lk')`;
      await app.until(rebuilt ? `!!document.querySelector('.onb .ofl-router')` : `!!${advanced}`, 20_000);
      if (!rebuilt) await app.run(`${advanced}.click()`);
      const all = `[...document.querySelectorAll('.onb button')].find((b) => /^Use for/.test(b.getAttribute('aria-label') ?? b.textContent.trim()))`;
      await app.until(`!!${all}`, 20_000);
      await app.run(`${all}.click()`);
      const now = await eventually(() => rows("workspace")[0].routing.harness_sources?.opencode, "OpenCode on several");
      assert.deepEqual([now.account, now.pill_router], [true, true], J(now));
    } finally {
      await at.close();
    }
  });

  const [X, Y] = ["OpenRouter", "Acme Router"];
  const row = (h) => `document.querySelector('.onb .onb-hr[data-harness=${h}]')`;
  const atHarnesses = `!!document.querySelector('.onb .onb-hr') && !!document.querySelector('.ofl') === ${rebuilt}`;

  test(`${guide} switches a harness's API providers one at a time, its other sources kept, never off its last`, async (t) => {
    const at = await start(t, features);
    const { app, cmd, eventually, rows } = at;
    const sources = (h) => rows("workspace")[0].routing.harness_sources?.[h] ?? {};
    const on = (h) => [!!sources(h).account, !!sources(h).pill_router, sources(h).providers ?? []];
    const turn = (h, provider) => `${row(h)}?.querySelector('.hx-api li[data-source=${J(`api:${provider}`)}] [role=switch]')`;
    /** Each provider's switch as it stands: on or off, and whether it can be turned. */
    const read = (h) => `[${[X, Y].map((p) => `((s) => s && [s.getAttribute('aria-checked') === 'true', !s.matches(':disabled, [aria-disabled=true]')])(${turn(h, p)})`)}]`;
    const says = (h, x, y) => app.until(`JSON.stringify(${read(h)}) === ${J(J([x, y]))}`, 10_000);
    /** Turns a provider: the hub is on `want`, and the switches still say `x` and `y` once it has answered. */
    const flip = async (h, provider, want, x, y) => {
      await app.run(`(${turn(h, provider)}.click(), true)`);
      await eventually(() => J(on(h)) === J(want), () => `${h} on ${J(want)}: ${J(on(h))}`);
      await says(h, x, y);
      await wait(500);
      assert.deepEqual(await app.run(read(h)), [x, y], `${h}: they stay`);
    };
    try {
      for (const harness of ["opencode", "pi"]) cmd("harness.set_sources", { harness, account: false, pill_router: false, providers: [X] });
      await app.run(`location.hash = '#/onboarding/harnesses'`);
      await app.until(atHarnesses, 20_000);
      for (const h of ["opencode", "pi"]) {
        step(`${h}, on a provider alone: the other beside it, then in its place`);
        await app.until(`!!${row(h)}`, 20_000);
        await app.run(`${row(h)}.querySelector('.onb-hb').click()`);
        await says(h, [true, false], [false, true]);
        await flip(h, Y, [false, false, [X, Y]], [true, true], [true, true]);
        await flip(h, X, [false, false, [Y]], [false, true], [true, false]);
      }
      step("beside OpenCode's account and pill-router: both kept");
      cmd("harness.set_sources", { harness: "opencode", account: true, pill_router: true, providers: [X] });
      await app.run(`${row("opencode")}.querySelector('.onb-hb').click()`);
      // The page hears of it a moment later: until then the older guide is on API provider still, and a press there is nothing.
      const [ways, way] = rebuilt ? [".onb-way", "Use an API key"] : [".onb-seg [data-slot=segmented-control-item]:not([aria-checked=true])", "API provider"];
      const api = `[...(${row("opencode")}?.querySelectorAll('${ways}') ?? [])].find((b) => b.textContent.trim() === ${J(way)})`;
      await app.until(`!!${api}`, 10_000);
      await app.run(`${api}.click()`);
      await says("opencode", [true, true], [false, true]);
      await flip("opencode", Y, [true, true, [X, Y]], [true, true], [true, true]);
      await flip("opencode", X, [true, true, [Y]], [false, true], [true, true]);
    } finally {
      await at.close();
    }
  });

  test(`${guide}'s provider dropdown, on a hub of one source a harness, moves from one provider to another and stays there`, async (t) => {
    const at = await start(t, rebuilt ? "" : "-onboarding_flow");
    const { app, cmd, eventually, rows } = at;
    const select = (h) => `${row(h)}?.querySelector('.hx-api .hx-sel > select')`;
    const says = (h, provider) => app.until(`(${select(h)})?.value === ${J(provider)} && !(${select(h)}).disabled`, 10_000);
    const on = (h) => rows("workspace")[0].routing.harnesses?.[h] ?? {};
    try {
      for (const harness of ["opencode", "pi"]) cmd("harness.set_auth", { harness, mode: "api", provider: X });
      await app.run(`location.hash = '#/onboarding/harnesses'`);
      await app.until(atHarnesses, 20_000);
      for (const h of ["opencode", "pi"]) {
        step(h);
        await app.until(`!!${row(h)}`, 20_000);
        await app.run(`${row(h)}.querySelector('.onb-hb').click()`);
        await says(h, X);
        for (const provider of [Y, X]) {
          await app.run(`(() => { const s = ${select(h)}; s.value = ${J(provider)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
          await eventually(() => on(h).mode === "api" && on(h).provider === provider, () => `${h} on ${provider}: ${J(on(h))}`);
          await says(h, provider);
          await wait(500);
          assert.equal(await app.run(`(${select(h)}).value`), provider, `${h}: it stays`);
        }
      }
    } finally {
      await at.close();
    }
  });
}

test("a model switched off on a harness's page stays in its place, off, and is off after a reload", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, eventually, rows } = at;
  try {
    for (const [harness, source] of [["pi", "pill_router"], ["opencode", PIN]]) {
      step(`${harness}, on ${source}`);
      const group = `document.querySelector('.ms-models .ms-group[data-source=${J(source)}]')`;
      /** The source's rows as they stand: each switch's name, and whether it is on. */
      const list = () => app.run(`[...(${group}?.querySelectorAll('li [role=switch]') ?? [])].map((s) => [s.getAttribute('aria-label'), s.getAttribute('aria-checked')])`);
      const page = async (least) => {
        await app.run(`location.hash = '#/settings/models/${harness}'`);
        await app.until(`(${group}?.querySelectorAll('li [role=switch]').length ?? 0) >= ${least}`, 20_000);
      };
      await page(2);
      const before = await list();
      assert.ok(before.every(([, on]) => on === "true"), J(before));
      const [name] = before[0];
      const model = await app.run(`${group}.querySelector('li [title]').getAttribute('title')`);
      await app.run(`${group}.querySelector('li [role=switch]').click()`);
      await eventually(() => rows("workspace")[0].routing.harness_models?.[harness]?.[source]?.[model] === false, () => `${model} off on ${source}: ${J(rows("workspace")[0].routing.harness_models)}`);
      const off = `[...${group}.querySelectorAll('li [role=switch]')].find((s) => s.getAttribute('aria-label') === ${J(name)})`;
      await app.until(`${off}?.getAttribute('aria-checked') === 'false'`, 10_000);
      await wait(500);
      assert.deepEqual(await list(), before.map(([n, on], i) => [n, i ? on : "false"]), "every row where it was, the first off");
      // The page left and come back to: only what is on is listed.
      await app.run(`(window.__left = true)`);
      await app.send("Page.reload", {});
      await app.until(`!window.__left && typeof __pill !== 'undefined' && __pill.the().status.caughtUp`, 30_000);
      await page(before.length - 1);
      assert.deepEqual(await list(), before.slice(1), "still off after a reload");
    }
  } finally {
    await at.close();
  }
});

/**
 * On the page's next load, what its worker says of the accounts is held back until `__letGo()`: the list of them
 * (`sessionStorage.held` "list"), or the rows alone, the list already there ("rows"). Everything else comes as it does.
 */
const HOLD_ACCOUNTS = `(() => {
  const held = location.protocol === 'about:' ? null : sessionStorage.getItem('held');
  if (!held) return;
  const Real = window.Worker, subs = new Set(), kept = new Map(), hears = [];
  let gone = false, last = 0;
  const about = (w) => (held === 'list' ? w?.list?.kind === 'account' : w?.row?.kind === 'account');
  const note = (m) => { for (const s of m?.op === 'sub' ? [m] : m?.op === 'subs' ? m.subs : []) if (about(s.what)) subs.add(s.sub); };
  const hear = (fn) => (e) => {
    const m = e.data;
    if (gone || m?.op !== 'values') return fn(e);
    last = m.rev;
    const pass = m.values.filter((v) => !subs.has(v.sub) || (kept.set(v.sub, v), false));
    fn(pass.length === m.values.length ? e : new MessageEvent('message', { data: { ...m, values: pass } }));
  };
  window.Worker = class extends Real {
    postMessage(m, ...rest) { note(m); super.postMessage(m, ...rest); }
    addEventListener(type, fn, ...rest) { const f = type === 'message' ? hear(fn) : fn; if (type === 'message') hears.push(f); super.addEventListener(type, f, ...rest); }
    set onmessage(fn) { const f = hear(fn); hears.push(f); super.onmessage = f; }
  };
  window.__held = () => kept.size;
  window.__letGo = () => { gone = true; const values = [...kept.values()]; for (const f of hears) f(new MessageEvent('message', { data: { op: 'values', values, rev: last } })); return values.length; };
})()`;

test("a picker opened before the accounts are in, the rest of the catalogue there, waits for them: every source in place, and no row moves after", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, cmd } = at;
  /** The sources OpenCode offers the model on, in the open picker. */
  const sources = () => app.run(`[...document.querySelectorAll('${MP} .u-mp-row')].filter((r) => (r.querySelector('.u-mp-pick').getAttribute('aria-label') ?? '').includes('OpenCode')).map((r) => r.querySelector('.u-mp-src')?.textContent ?? '')`);
  const count = `document.querySelectorAll('${MP} .u-mp-row').length`;
  /** Every row of `kind` is on the page, by a list the pickers watch. */
  const come = (kind, order) => `((keys) => !!keys?.length && keys.every((k) => !!__pill.the().row(${J(kind)}, k)))(__pill.the().list(${J({ kind, ...(order ? { order: [{ field: order }] } : {}) })}))`;
  try {
    cmd("workspace.set_default_model", { model: SONNET, harness: "opencode" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_ACCOUNTS });
    for (const [name, hash, chip] of [
      ["a new project's role", "#/settings/projects/add", `document.querySelector('.np-role[data-role=hive] .u-mp-chip')`],
      ["a new thread", "#/", chipOf(".comp")],
    ]) {
      for (const held of ["list", "rows"]) {
        step(`${name}, the accounts' ${held} held`);
        await app.run(`(sessionStorage.setItem('held', ${J(held)}), window.__left = true)`);
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${hash}` });
        await app.until(`typeof __pill !== 'undefined' && !!window.__letGo && __pill.the().status.caughtUp`, 30_000);
        if (hash === "#/") await app.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`);
        await app.until(`${TEAM} && !!${chip} && ${come("harness", "name")} && ${come("model", "name")} && ${come("workspace")} && __held() > 0`, 20_000);
        await openPicker(app, chip);
        await wait(300);
        const early = await app.run(`[...document.querySelectorAll('${MP} .u-mp-row')].map((r) => r.innerText.replace(/\\s+/g, ' '))`);
        assert.deepEqual(early, [], `${name}, ${held}: none of the rows while some are still to come`);
        assert.ok((await app.run(`__letGo()`)) > 0, "the accounts were held");
        await app.until(`${count} > 0`, 10_000);
        await search(app, SONNET);
        await settle(app, MP);
        const all = await sources();
        // Acme Router does not serve this model.
        assert.deepEqual(all, ["pill-router", "OpenRouter"], `${name}, ${held}: every source that runs it, never opened again`);

        // OpenRouter switched off for OpenCode: the open picker keeps its rows, the next one has none of it.
        cmd("harness.set_sources", { ...FULL, providers: ["Acme Router"] });
        await app.until(`((k) => { const s = __pill.the().row('workspace', k)?.routing?.harness_sources?.opencode?.providers; return !!s && !s.includes('OpenRouter'); })(__pill.the().list({ kind: 'workspace' })?.[0])`, 10_000);
        await wait(300);
        assert.deepEqual(await sources(), all, `${name}, ${held}: no row moves while it is open`);
        await closePicker(app);
        await openPicker(app, chip);
        await search(app, SONNET);
        await settle(app, MP);
        const next = await sources();
        assert.ok(next.length > 0 && !next.includes("OpenRouter"), `${name}, ${held}: the next open has the change: ${J(next)}`);
        await closePicker(app);
        cmd("harness.set_sources", FULL);
      }
    }
  } finally {
    await at.close();
  }
});

/**
 * On the page's next load, the hub's welcome is kept from it until `__welcome()`: every status its worker says goes on
 * with no `features`, as while a first dial hangs. The rows come as they do.
 */
const HOLD_WELCOME = `(() => {
  if (location.protocol === 'about:') return;
  const Real = window.Worker, hears = [];
  let gone = false, last = null;
  const hear = (fn) => (e) => {
    const m = e.data;
    if (gone || m?.op !== 'status' || !Array.isArray(m.status.features)) return fn(e);
    last = m;
    const { features: _, ...status } = m.status;
    fn(new MessageEvent('message', { data: { ...m, status } }));
  };
  window.Worker = class extends Real {
    addEventListener(type, fn, ...rest) { const f = type === 'message' ? hear(fn) : fn; if (type === 'message') hears.push(f); super.addEventListener(type, f, ...rest); }
    set onmessage(fn) { const f = hear(fn); hears.push(f); super.onmessage = f; }
  };
  window.__heldWelcome = () => !!last;
  window.__welcome = () => { gone = true; for (const f of hears) f(new MessageEvent('message', { data: last })); return true; };
})()`;

test("a picker opened before the hub's first welcome has its rows at once; the welcome adds every source in place, the words, the focus and the chosen row kept", async (t) => {
  const at = await start(t, "multi_source_harnesses");
  const { app, cmd } = at;
  const all = `[...document.querySelectorAll('${MP} .u-mp-row')]`;
  const ofOpenCode = `${all}.filter((r) => r.dataset.k.startsWith('opencode\\u0001${SONNET}'))`;
  const sources = () => app.run(`${ofOpenCode}.map((r) => r.querySelector('.u-mp-src')?.textContent ?? '')`);
  /** The strip's harness the focus is on, by its name; null off the strip. And whether it is the one lit. */
  const strip = () => app.run(`((e) => [e?.classList.contains('u-mp-view') ? e.getAttribute('aria-label') : null, e?.getAttribute('aria-checked') === 'true'])(document.activeElement)`);
  // A person's own keys: a row not walked to has its star hidden.
  const key = async (name, code) => {
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code });
    await wait(50);
  };
  /** Where the focus is: the search, or a row by its key and which of its controls. */
  const focus = () => app.run(`((e) => e?.classList.contains('u-mp-q') ? 'search' : [e?.closest('.u-mp-row')?.dataset.k ?? null, e?.dataset?.c ?? null])(document.activeElement)`);
  const look = () => app.run(`(() => { const m = document.querySelector('${MP}'), l = m.querySelector('.u-mp-list').getBoundingClientRect(), c = m.querySelector('.u-mp-pick[aria-current=true]')?.closest('.u-mp-row'), b = c?.getBoundingClientRect(); return { rows: ${all}.map((r) => r.dataset.k), on: m.querySelector('.u-mp-view[aria-checked=true]')?.getAttribute('aria-label') ?? null, chosen: c?.dataset.k ?? null, inSight: !!b && b.top >= l.top - 0.5 && b.bottom <= l.bottom + 0.5, size: m.style.getPropertyValue('--u-mp-rows'), dock: m.style.getPropertyValue('--u-mp-dock') }; })()`);
  /** The app loaded afresh, the welcome held, and the new thread's picker open. */
  const early = async () => {
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
    await app.until(`typeof __pill !== 'undefined' && !!window.__welcome && __heldWelcome() && __pill.the().status.caughtUp && !__pill.the().status.features`, 30_000);
    await app.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`);
    await app.until(`!!${chipOf(".comp")}?.querySelector('.u-mp-mk')`, 20_000);
    await wait(500);
    await openPicker(app, chipOf(".comp"));
    await app.until(`${all}.length > 0`, 5_000);
    await settle(app, MP);
  };
  const welcome = async () => {
    await app.run(`__welcome()`);
    await app.until(`${ofOpenCode}.some((r) => !!r.querySelector('.u-mp-src'))`, 10_000);
    await settle(app, MP);
  };
  const FULL_SET = ["pill-router", "OpenRouter"];
  try {
    cmd("harness.set_sources", LED);
    cmd("workspace.set_default_model", { model: SONNET, harness: "opencode" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_WELCOME });

    step("as it opens: the view, the chosen row and the box end as if opened after the welcome");
    await early();
    assert.deepEqual(await sources(), [""], "its one way in, at once");
    await welcome();
    assert.deepEqual(await sources(), FULL_SET);
    const late = await look();
    console.log(J({ ...late, rows: late.rows.length }));
    assert.deepEqual([late.on, late.inSight], ["OpenCode", true], J(late));
    await closePicker(app);
    await openPicker(app, chipOf(".comp"));
    await settle(app, MP);
    assert.deepEqual(late, await look(), "the same as opened after it");
    await closePicker(app);

    step("words typed stay, and so does the focus in the search");
    await early();
    await search(app, SONNET);
    await app.run(`document.querySelector('${MP} .u-mp-q').focus()`);
    await welcome();
    assert.deepEqual([await sources(), await focus(), await app.run(`document.querySelector('${MP} .u-mp-q').value`)], [FULL_SET, "search", SONNET]);
    await closePicker(app);

    step("the focus on a row that comes back on a source goes to its model's");
    await early();
    // Down to the chosen row, then along it.
    await app.run(`document.querySelector('${MP} .u-mp-q').focus()`);
    await key("ArrowDown", 40);
    const walked = [await focus()];
    for (let i = 0; i < 12 && walked.at(-1)[1] !== "star"; i++) walked.push((await key("ArrowRight", 39), await focus()));
    const before = walked.at(-1);
    assert.deepEqual(before, [await app.run(`${ofOpenCode}[0].dataset.k`), "star"], `on the star of the chosen row: ${J(walked)}`);
    await welcome();
    const [k, c] = await focus();
    assert.deepEqual([k === before[0], k?.startsWith(`${before[0]}\u0001`), c], [false, true, "star"], J([before, k, c]));
    await closePicker(app);

    step("the focus on the strip stays on its harness, and the arrows go on from it");
    await early();
    await app.run(`document.querySelector('${MP} .u-mp-q').focus()`);
    await key("Tab", 9);
    assert.deepEqual(await strip(), ["OpenCode", true]);
    await welcome();
    assert.deepEqual([await sources(), await strip()], [FULL_SET, ["OpenCode", true]]);
    await key("ArrowLeft", 37);
    const [moved, lit] = await strip();
    assert.ok(moved && moved !== "OpenCode" && lit, J([moved, lit]));
    await closePicker(app);

    step("once welcomed, a change of the catalogue waits for the next open");
    await early();
    await welcome();
    cmd("harness.set_sources", { ...LED, providers: ["Acme Router"] });
    await app.until(`((k) => { const s = __pill.the().row('workspace', k)?.routing?.harness_sources?.opencode?.providers; return !!s && !s.includes('OpenRouter'); })(__pill.the().list({ kind: 'workspace' })?.[0])`, 10_000);
    await wait(300);
    assert.deepEqual(await sources(), FULL_SET);
    await closePicker(app);
    cmd("harness.set_sources", LED);

    step("a view whose harness has no row left gives way to the one it opens on");
    cmd("workspace.set_default_model", { model: "Sonnet 5.5", harness: "claude-code" });
    await early();
    const first = await look();
    assert.ok(first.on && first.on !== "OpenCode" && first.chosen, J(first));
    await app.run(`document.querySelector('${MP} .u-mp-q').focus()`);
    await key("Tab", 9);
    for (let i = 0; i < 12 && (await strip())[0] !== "OpenCode"; i++) await key("ArrowRight", 39);
    assert.deepEqual(await strip(), ["OpenCode", true]);
    const shown = await look();
    assert.ok(shown.on === "OpenCode" && shown.rows.length > 0, J(shown));
    // Taken away while the welcome is still to come: no row moves until it does.
    cmd("harness.remove", { harness: "opencode" });
    await app.until(`!__pill.the().row('harness', 'opencode')`, 10_000);
    await wait(300);
    assert.deepEqual((await look()).rows, shown.rows, "no row moves before the welcome");
    await app.run(`__welcome()`);
    await app.until(`![...document.querySelectorAll('${MP} .u-mp-view')].some((b) => b.getAttribute('aria-label') === 'OpenCode')`, 10_000);
    await settle(app, MP);
    const left = await look();
    assert.deepEqual([left.on, left.chosen, left.rows.length > 0], [first.on, first.chosen, true], J(left));
    assert.deepEqual(await strip(), [first.on, true], "and the focus to its button");
  } finally {
    await at.close();
  }
});
