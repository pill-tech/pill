// The rebuilt setup guide on a real hub with nothing in it, used as a person uses it: only where the hub offers it, each
// step really done at the hub, and closed into the app. A normal build: nothing of the review's own is in it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { LAYER, leasedAntigravity } from "./account-layer.mjs";
import { contrast, near, pixels, rgb } from "./forced-colors-pixels.mjs";
import { UNRULED } from "./onboarding-flat-capsule.mjs";

const J = JSON.stringify;
/** The app on a hub that offers exactly these parts (or one started with this environment), nothing added and no account;
 *  stopped with the test (`t`). */
async function open(t, features, more = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(typeof features === "string" ? { PILL_HUB_FEATURES: features } : features);
  try {
    const app = await openApp({ bare: true, webgl: false, dist: process.env.FLOW_DIST ?? "", signal: t.signal, ...more });
    for (const a of rows(app.hub, "account")) cmd(app.hub, "account.remove", { account: a.name });
    for (const h of rows(app.hub, "harness").filter((x) => x.state !== "available")) cmd(app.hub, "harness.remove", { harness: h.name });
    return app;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const NEW = "none,capsules,onboarding_flow";
const button = (words) => `[...document.querySelectorAll('.ofl button, .ofl a')].find((b) => (b.getAttribute('aria-label') ?? b.textContent).trim() === ${J(words)})`;
const press = async (app, words) => {
  await app.until(`!!${button(words)}`, 10_000);
  await app.run(`${button(words)}.click()`);
};
const at = (app, step) => app.until(`document.querySelector('.ofl-main')?.dataset.step === ${J(step)}`, 10_000);
const workspace = (app) => rows(app.hub, "workspace")[0];
const type = (app, sel, words) => app.run(`(() => { const e = document.querySelector(${J(sel)}); e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
/** Waits for the hub itself to say so. */
const hubSays = async (what, look) => {
  for (let i = 0; i < 100; i++) {
    if (look()) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(`the hub never had it: ${what}`);
};

test("a hub that does not offer it: the guide is as it was", async (t) => {
  const app = await open(t, "none,capsules");
  try {
    await app.run(`__pill.onboarding.open('welcome')`);
    await app.until(`document.querySelector('.onb #onb-h')?.textContent.trim() === 'Welcome to Pill'`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.ofl')`), false);
  } finally {
    await app.close();
  }
});

for (const [track, env] of [["Redpill", { PILL_HUB_REDPILL: "1" }], ["Stable", {}]])
  test(`a ${track} hub told nothing: the guide is the rebuilt one`, async (t) => {
    const app = await open(t, env);
    try {
      await app.run(`__pill.onboarding.open('welcome')`);
      await app.until(`document.querySelector('.ofl-main')?.dataset.step === 'welcome'`, 20_000);
      assert.equal(await app.run(`!!document.querySelector('.ofl')`), true);
    } finally {
      await app.close();
    }
  });

test("offered: told, named, connected later, pill.link on, and into Pill; each at the hub", async (t) => {
  const app = await open(t, NEW, { listen: true });
  try {
    await app.run(`__pill.onboarding.open('welcome')`);
    await at(app, "welcome");
    assert.equal(await app.run(`!!document.querySelector('.ofl-rv, .cft-bar')`), false, "nothing of the review's own");

    // Told: printed as it is typed, and the field is ready for the next.
    await type(app, ".ofl-cp input", "Prices include tax");
    await app.until(`!${button("Tell them")}.hasAttribute('aria-disabled')`);
    // its arrow is seen on it: another ink than its own ground
    await new Promise((r) => setTimeout(r, 400));
    const ink = await app.run(`(() => { const c = getComputedStyle(${button("Tell them")}); return [c.color, c.backgroundColor]; })()`);
    assert.notEqual(ink[0], ink[1]);
    await press(app, "Tell them");
    await app.until(`document.querySelector('.ofl-cp input').value === ''`);

    // Named, by one of the names offered: at once in the field, and at the hub.
    await press(app, "Set up Pill");
    await at(app, "assistant");
    await app.until(`document.activeElement?.id === 'onb-h'`, 5_000);
    await press(app, "Otto");
    await app.until(`document.querySelector('#onb-name').value === 'Otto'`);
    await hubSays("Otto", () => workspace(app).assistant_name === "Otto");
    assert.equal(await app.run(`document.querySelector('#onb-name').value`), "Otto", "and it stays");
    // Typed over it.
    await type(app, "#onb-name", "Ada Two");
    await press(app, "Continue");
    await at(app, "harnesses");
    await hubSays("Ada Two", () => workspace(app).assistant_name === "Ada Two");

    // The demo's machine never says what it has: the two to start with are there all the same.
    // Added, open on its way in; nothing can run yet, so Continue waits and Skip does not.
    await press(app, "Add Claude");
    await app.until(`!!document.querySelector('.ofl .onb-hr[data-harness="claude-code"].open .acx-go')`, 20_000);
    await hubSays("Claude", () => rows(app.hub, "harness").some((h) => h.name === "claude-code" && h.state !== "available"));
    // Its one account is one button, never a tab and a list of one; an API key is beside it, and Cancel is back here.
    const panel = () => app.run(`(() => { const r = document.querySelector('.ofl .onb-hr[data-harness="claude-code"]'); return { tabs: r.querySelectorAll('[data-slot=segmented-control]').length, rows: r.querySelectorAll('.acx-acct li').length, buttons: [...r.querySelectorAll('.onb-hx button')].map((b) => b.textContent.trim()) }; })()`);
    const ONE = { tabs: 0, rows: 0, buttons: ["Sign in with Claude", "Use an API key"] };
    assert.deepEqual(await panel(), ONE);
    // (by a key: the keyboard goes on into what it opened)
    await app.run(`(${button("Use an API key")}.focus(), ${button("Use an API key")}.click())`);
    await app.until(`document.querySelectorAll('.ofl .onb-hr.open .acx-preset').length > 1`, 10_000);
    await app.until(`!!document.activeElement?.closest('.ofl .onb-hr.open .acx-add')`, 5_000);
    await press(app, "Cancel");
    await app.until(`!!document.querySelector('.ofl .onb-hr.open .acx-one')`, 10_000);
    assert.deepEqual(await panel(), ONE);
    // Pressed: the sign-in's own page, and calling it off is back at the one button.
    await press(app, "Sign in with Claude");
    await app.until(`!!document.querySelector('.ofl .onb-hr.open .acx-one :is(.stf, .acx-dev)')`, 20_000);
    assert.equal(await app.run(`[...document.querySelectorAll('.ofl .onb-hr.open .onb-hx button')].some((b) => b.textContent.trim() === 'Sign in with Claude')`), false);
    await press(app, "Cancel");
    await app.until(`[...document.querySelectorAll('.ofl .onb-hr.open .onb-hx button')].some((b) => b.textContent.trim() === 'Sign in with Claude')`, 20_000);
    assert.equal(await app.run(`${button("Continue")}.getAttribute('aria-disabled')`), "true");
    await press(app, "Continue");
    assert.equal(await app.run(`document.querySelector('.ofl-main').dataset.step`), "harnesses");
    await press(app, "Skip for now");
    await at(app, "devices");

    // pill.link, turned on.
    await press(app, "Turn on pill.link");
    await hubSays("pill.link", () => workspace(app).connection?.relay?.on === true);
    // (the button that turned it on comes to say Skip: a press in that same moment is taken for a second one on what it was)
    await app.until(`document.querySelector('.ofl-acts .onb-btn').textContent.trim() === 'Skip for now'`, 10_000);
    await new Promise((r) => setTimeout(r, 800));
    await press(app, "Skip for now");
    await at(app, "ready");
    assert.equal(await app.run(`document.querySelector('#onb-h').textContent.trim()`), "Almost there");

    await press(app, "Open Pill");
    await app.until(`!document.querySelector('.onb')`, 10_000);
    assert.equal(await app.run(`localStorage.getItem('pill.welcome-seen')`), "1");
    assert.equal(await app.run(`document.documentElement.dataset.launch ?? ''`), "", "nothing left on its way");
    assert.deepEqual(app.said.filter((x) => x.level === "error" && !/WebGL|favicon|Failed to load resource/.test(x.text)).map((x) => x.text.slice(0, 300)), []);
  } finally {
    await app.close();
  }
});

test("where nothing can be drawn: the same capsules, flat, in the same places, with what was told on them", async (t) => {
  const app = await open(t, NEW);
  try {
    await app.run(`__pill.onboarding.open('welcome')`);
    await app.until(`document.querySelectorAll('.ofl-flat').length === 10`, 20_000);
    await app.until(`[...document.querySelectorAll('.ofl-flat')].filter((x) => x.textContent.trim() === 'We ship Fridays').length >= 9`, 10_000);
    await press(app, "Set up Pill");
    await at(app, "assistant");
    await app.until(`[...document.querySelectorAll('.ofl-flat')].some((x) => x.textContent.trim() === 'Pill-E')`);
  } finally {
    await app.close();
  }
});

// (`keys`: what is left of the page over them, as an iPhone's and an iPad's leave it)
for (const [name, width, height, keys] of [["a phone's", 390, 844, 400], ["an iPad's, on its side,", 1194, 834, 414], ["a small iPad's, on its side,", 1024, 768, 348]])
test(`${name} keyboard up: the field typed in is on screen, with nothing over it`, async (t) => {
  const app = await open(t, NEW, { width, height });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [step, field] of [["welcome", ".ofl-cp input"], ["assistant", "#onb-name"]]) {
      await app.run(`__pill.onboarding.open(${J(step)})`);
      await at(app, step);
      // an iPhone's keys and Safari's bar over the page, as the browser says it; shell/viewport.ts does the rest
      // the screen's heading takes the focus as it opens; then the member taps the field
      await app.until(`document.activeElement?.id === 'onb-h'`, 5_000);
      await new Promise((r) => setTimeout(r, 200));
      await app.run(`document.querySelector(${J(field)}).focus()`);
      assert.equal(await app.run(`document.activeElement === document.querySelector(${J(field)})`), true);
      await app.run(`(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${keys} }), Object.defineProperty(visualViewport, 'offsetTop', { configurable: true, get: () => 0 }), visualViewport.dispatchEvent(new Event('resize')), true)`);
      await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
      await new Promise((r) => setTimeout(r, 900));
      const seen = await app.run(`(() => { const e = document.querySelector(${J(field)}); const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, on: document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === e, room: document.querySelector('.ofl-room').getBoundingClientRect().height }; })()`);
      assert.ok(seen.on && seen.top >= 0 && seen.bottom <= keys, `${step}: ${J(seen)}`);
      assert.ok(seen.room >= 90, `${step}: the capsule is still there: ${J(seen)}`);
      await app.run(`(document.activeElement.blur(), delete visualViewport.height, delete visualViewport.offsetTop, visualViewport.dispatchEvent(new Event('resize')), true)`);
      await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    }
  } finally {
    await app.close();
  }
});

/** The harness's row, and the words of what can be pressed in it. */
const rowOf = (id) => `document.querySelector('.ofl .onb-hr[data-harness="${id}"]')`;
const pressable = (id) => `[...${rowOf(id)}.querySelectorAll('.onb-hx button, .onb-hx a')].map((b) => b.textContent.trim())`;
/** Pressed by a key: the focus is on it, and the click has no pointer behind it. */
const byKey = (app, words) => app.run(`(() => { const b = ${button(words)}; b.focus(); b.click(); return true; })()`);
/** Every command of this name is sent, and answered, this much later. */
const slowly = (app, name, before, after = 0) =>
  app.run(`(() => { const p = __pill.the(); const send = p.send.bind(p); const wait = (ms) => new Promise((r) => setTimeout(r, ms)); p.send = (n, ...rest) => { if (n !== ${J(name)}) return send(n, ...rest); const sent = wait(${before}).then(() => send(n, ...rest).answer); return { id: 'late', answer: sent.then((a) => wait(${after}).then(() => a)) }; }; return true; })()`);
const add = (app, name) => cmd(app.hub, "harness.add", { name, version: "latest" });
/** Its row open on its way in. */
const opened = async (app, id) => {
  await app.until(`!!${rowOf(id)}`, 20_000);
  await app.run(`(${rowOf(id)}.classList.contains('open') || ${rowOf(id)}.querySelector('.onb-hb').click(), true)`);
  await app.until(`!!${rowOf(id)}.querySelector('.onb-real')`, 10_000);
};

test("signed in by the keyboard: the focus stays on the button while it starts, goes on to the sign-in's page, and comes back", async (t) => {
  const app = await open(t, NEW);
  try {
    add(app, "claude-code");
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    await opened(app, "claude-code");
    await app.until(`!!${button("Sign in with Claude")}`, 10_000);
    await slowly(app, "account.sign_in", 700);
    await byKey(app, "Sign in with Claude");
    await app.until(`${button("Sign in with Claude")}?.getAttribute('aria-disabled') === 'true'`, 5_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`document.activeElement === ${button("Sign in with Claude")}`), true, "held, not dropped");
    // a second press does nothing: never the API key's flow, nor a second sign-in
    await app.run(`(document.activeElement.click(), true)`);
    await app.until(`!!document.activeElement?.closest('.ofl .onb-hr.open .acx-one :is(.stf, .acx-dev)')`, 20_000);
    await app.until(`document.activeElement?.matches('.ofl .onb-hr.open a.acx-go[href]')`, 10_000);
    assert.equal(await app.run(`document.querySelectorAll('.ofl .onb-hr.open .acx-preset').length`), 0);
    assert.equal(rows(app.hub, "account").length, 1);
    // Called off: back on the one button.
    await byKey(app, "Cancel");
    await app.until(`!!document.activeElement && document.activeElement === ${button("Sign in with Claude")}`, 20_000);
  } finally {
    await app.close();
  }
});

test("a press by the pointer after one by a key: nothing takes the focus into a field", async (t) => {
  const app = await open(t, NEW);
  /** Pressed as a mouse does it, where it stands on the screen. */
  const byPointer = async (words) => {
    const { x, y } = await app.run(`(() => { const b = ${button(words)}; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  };
  try {
    add(app, "claude-code");
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    await opened(app, "claude-code");
    await app.until(`!!${button("Use an API key")}`, 10_000);
    // by a key: on into what it opened, and still looking out for what may replace it
    await byKey(app, "Use an API key");
    await app.until(`!!document.activeElement?.closest('.ofl .onb-hr.open .acx-add')`, 5_000);
    // by the pointer: that is over, on the way out and on the way in again
    await byPointer("Cancel");
    await app.until(`!!document.querySelector('.ofl .onb-hr.open .acx-one')`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`!!document.activeElement?.closest('.ofl .onb-hr.open .onb-real')`), false, "Cancel by the pointer");
    await byPointer("Use an API key");
    await app.until(`document.querySelectorAll('.ofl .onb-hr.open .acx-preset').length > 1`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`!!document.activeElement?.closest('.ofl .onb-hr.open .acx-add')`), false, "in again by the pointer");
  } finally {
    await app.close();
  }
});

/** A pill-router on this machine, serving Pi, stopped with the test. */
async function router(t) {
  const says = J({ service: "pill-router", version: "0.2.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: false } }, models: [{ id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex", "opencode", "pi"] }] });
  const server = createServer((req, res) => (res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" }), res.end(req.url === "/v1/capabilities" ? says : "{}")));
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  t.after(() => server.close());
  return `http://127.0.0.1:${server.address().port}`;
}
/** Pi's providers wholly in sight, between the bar over them and the buttons at the foot. */
const IN_SIGHT = `(() => { const top = document.querySelector('.ofl-bar').getBoundingClientRect().bottom, foot = document.querySelector('.ofl-acts').getBoundingClientRect().top; return [...${rowOf("pi")}.querySelectorAll('.acx-preset')].filter((e) => { const r = e.getBoundingClientRect(); return r.height > 0 && r.top >= top - 0.5 && r.bottom <= foot + 0.5; }).length; })()`;

for (const on of [false, true])
  test(`Bring an API key with pill-router connected, Pi ${on ? "on it" : "not added"}: its providers, never pill-router's side`, async (t) => {
    const app = await open(t, NEW);
    try {
      const url = await router(t);
      assert.ok(cmd(app.hub, "pill_router.connect", { url }).ok);
      await hubSays("pill-router", () => !!workspace(app).pill_router?.status);
      if (on) {
        add(app, "pi");
        assert.ok(cmd(app.hub, "harness.set_auth", { harness: "pi", mode: "pill_router" }).ok);
        await hubSays("Pi on pill-router", () => workspace(app).routing?.harnesses?.pi?.mode === "pill_router");
      }
      await app.run(`__pill.onboarding.open('harnesses')`);
      await at(app, "harnesses");
      await app.until(`!!document.querySelector('.ofl .ofl-router [data-router]')`, 10_000);
      if (on) await app.until(`!!${rowOf("pi")}?.querySelector('.ok')`, 10_000);
      await press(app, "Bring an API key");
      await app.until(`${rowOf("pi")}?.querySelectorAll('.acx-preset').length > 1`, 10_000);
      await app.until(`!${button("Bring an API key")}`, 5_000);
      // Cancel: not set up, still its API side, with pill-router one press away; on pill-router, it is ready and folds.
      await press(app, "Cancel");
      await app.until(on ? `!${rowOf("pi")}.classList.contains('open') && !!${rowOf("pi")}.querySelector('.ok')` : `!${rowOf("pi")}.querySelector('.acx-preset') && ${pressable("pi")}.includes('Use pill-router')`, 10_000);
      if (on) assert.equal(workspace(app).routing.harnesses.pi.mode, "pill_router", "nothing told to the hub yet");
    } finally {
      await app.close();
    }
  });

for (const [view, width, height] of [["a phone", 390, 844], ["the desktop", 1440, 900]])
  test(`Bring an API key on ${view}: at least six providers in sight, the focus on Pi`, async (t) => {
    const app = await open(t, NEW, { width, height });
    try {
      if (width < 500) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.run(`__pill.onboarding.open('harnesses')`);
      await at(app, "harnesses");
      await app.until(`!!${rowOf("codex")}`, 10_000);
      await byKey(app, "Bring an API key");
      await app.until(`${rowOf("pi")}?.querySelectorAll('.acx-preset').length > 1`, 10_000);
      await app.until(`${IN_SIGHT} >= 6`, 5_000).catch(async () => assert.fail(`in sight: ${await app.run(IN_SIGHT)}`));
      assert.equal(await app.run(`document.activeElement === ${rowOf("pi")}.querySelector('.onb-hb')`), true);
    } finally {
      await app.close();
    }
  });

test("a leased account: its row and switch, and the other ways in are under it", async (t) => {
  const app = await open(t, NEW);
  try {
    add(app, "antigravity");
    await app.run(LAYER);
    await app.run(`(window.__shot.account('antigravity-broker', ${J(leasedAntigravity)}), window.__shot.auth.antigravity = { mode: 'account', account: 'antigravity-broker' }, window.__shot.tell())`);
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    await opened(app, "antigravity");
    await app.until(`!!${rowOf("antigravity")}.querySelector('.acx-acct [role=switch]')`, 10_000);
    const words = await app.run(pressable("antigravity"));
    assert.ok(words.includes("Use an API key"), J(words));
    assert.ok(!words.some((w) => /^Sign in/.test(w)), `nothing to sign in to: ${J(words)}`);
    await byKey(app, "Use an API key");
    await app.until(`${rowOf("antigravity")}.querySelectorAll('.acx-preset').length > 1`, 10_000);
    await press(app, "Cancel");
    await app.until(`!!${rowOf("antigravity")}.querySelector('.acx-acct [role=switch]') && ${pressable("antigravity")}.includes('Use an API key')`, 10_000);
  } finally {
    await app.close();
  }
});

test("Codex Security signs in with ChatGPT, as Codex does", async (t) => {
  const app = await open(t, NEW);
  try {
    add(app, "codex-security");
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    await opened(app, "codex-security");
    await app.until(`${pressable("codex-security")}.includes('Sign in with ChatGPT')`, 10_000);
  } finally {
    await app.close();
  }
});

test("one added from under More stays there, though its row is in before the hub's own answer", async (t) => {
  const app = await open(t, NEW);
  try {
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    await app.until(`!!${rowOf("codex")}`, 10_000);
    await slowly(app, "harness.add", 0, 2500);
    await app.run(`(document.querySelector('.ofl .ofl-more .onb-lk').click(), true)`);
    await press(app, "Add OpenCode");
    const folded = `!!${rowOf("opencode")}?.closest('.ofl-more')`;
    // its row is in: it can be set up, while the add is still on its way
    await app.until(`!!${button("Set up OpenCode")}`, 2_400);
    assert.equal(await app.run(folded), true, "before the answer");
    await app.until(`${rowOf("opencode")}.classList.contains('open')`, 10_000);
    assert.equal(await app.run(folded), true, "after it");
  } finally {
    await app.close();
  }
});

test("the first screen shows itself once, and never over what the member types", async (t) => {
  const app = await open(t, NEW);
  try {
    // typed as soon as there is a field, before the first line would be
    const typed = await app.run(`(async () => {
      __pill.onboarding.open('welcome');
      for (let e; ; await new Promise(requestAnimationFrame)) if ((e = document.querySelector('.ofl-cp input'))) return (e.focus(), (e.value = 'Mine'), e.dispatchEvent(new InputEvent('input', { bubbles: true })), true);
    })()`);
    assert.equal(typed, true);
    await app.until(`document.querySelectorAll('.ofl-flat').length === 10`, 20_000);
    await new Promise((r) => setTimeout(r, 2500));
    // (the second one, of the phone's step, has the assistant's name on it and is not seen here)
    const said = await app.run(`[...document.querySelectorAll('.ofl-flat')].filter((x) => getComputedStyle(x).opacity !== '0').map((x) => x.textContent.trim()).filter(Boolean)`);
    assert.deepEqual(said, ["Mine"]);
  } finally {
    await app.close();
  }
});

test("the member's language comes after the first screen does: every capsule says the app's line in it, whole, and none keeps the English", async (t) => {
  const app = await open(t, `${NEW},i18n_chinese`);
  // (the second one, of the phone's step, is not seen here)
  const seen = `[...document.querySelectorAll('.ofl-flat')].filter((x) => getComputedStyle(x).opacity !== '0')`;
  const says = `${seen}.map((x) => x.textContent.trim())`;
  try {
    await app.until("localStorage.getItem('pill.locale.enabled') === '1'", 30_000);
    // Before the line is told, and once all nine have it: then to the other Chinese, on the screen as it stands.
    for (const [when, locale, line] of [["before", "zh-CN", "每周五发布"], ["after", "zh-TW", "每週五發布"]]) {
      if (when === "before") {
        assert.equal(await app.run(`document.documentElement.lang`), "en");
        await app.run(`(__pill.onboarding.open('welcome'), true)`);
        await app.until(`!!document.querySelector('.ofl-cp input')`, 20_000);
      }
      cmd(app.hub, "member.set_ui_prefs", { locale });
      await app.until(`${says}.length === 9 && ${says}.every((x) => x === ${J(line)})`, 20_000);
      await new Promise((r) => setTimeout(r, 2500));
      assert.deepEqual(await app.run(says), Array(9).fill(line), `${locale}, ${when}: and it stays`);
      const cut = await app.run(`${seen}.map((x) => x.querySelector('span')).filter((s) => s.scrollWidth > s.clientWidth + 1).map((s) => [s.scrollWidth, s.clientWidth])`);
      assert.deepEqual(cut, [], `${locale}: cut short`);
    }
    // In English again, then what the member says is never said over.
    cmd(app.hub, "member.set_ui_prefs", { locale: "en" });
    await app.until(`${says}.every((x) => x === 'We ship Fridays')`, 20_000);
    await type(app, ".ofl-cp input", "Prices include tax");
    await press(app, "Tell them");
    await app.until(`${says}.every((x) => x === 'Prices include tax')`, 20_000);
    cmd(app.hub, "member.set_ui_prefs", { locale: "zh-CN" });
    await app.until(`document.documentElement.lang === 'zh-Hans'`, 20_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.deepEqual(await app.run(says), Array(9).fill("Prices include tax"));
    // A word being picked is never cut; picked, it keeps the room of eleven characters.
    const field = `document.querySelector('.ofl-cp input')`;
    const long = "价格都含税请记住这件事情吧";
    const input = (composing) => `(${field}.value = ${J(long)}, ${field}.dispatchEvent(new InputEvent('input', { bubbles: true, isComposing: ${composing} })), ${field}.value)`;
    assert.equal(await app.run(input(true)), long);
    assert.equal(await app.run(`(${field}.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })), ${field}.value)`), long.slice(0, 11));
  } finally {
    await app.close();
  }
});

test("typed and taken out again before the first line is told: the first line on every one of them, never blank ones", async (t) => {
  const app = await open(t, NEW);
  try {
    const typed = await app.run(`(async () => {
      __pill.onboarding.open('welcome');
      const say = (e, words) => ((e.value = words), e.dispatchEvent(new InputEvent('input', { bubbles: true })));
      for (let e; ; await new Promise(requestAnimationFrame)) if ((e = document.querySelector('.ofl-cp input'))) return (e.focus(), say(e, 'M'), await new Promise(requestAnimationFrame), say(e, ''), true);
    })()`);
    assert.equal(typed, true);
    await app.until(`document.querySelectorAll('.ofl-flat').length === 10`, 20_000);
    await new Promise((r) => setTimeout(r, 2500));
    // (the second one, of the phone's step, is not seen here)
    const said = await app.run(`[...document.querySelectorAll('.ofl-flat')].filter((x) => getComputedStyle(x).opacity !== '0').map((x) => x.textContent.trim())`);
    assert.deepEqual(said, Array(9).fill("We ship Fridays"));
  } finally {
    await app.close();
  }
});

test("the phone's button, pressed again as it comes to say Skip, skips nothing; a moment later it does", async (t) => {
  const app = await open(t, NEW);
  try {
    await app.run(`__pill.onboarding.open('devices')`);
    await at(app, "devices");
    const pri = `document.querySelector('.ofl-acts .onb-btn')`;
    await app.until(`!!${pri} && ${pri}.textContent.trim() !== 'Skip for now'`, 10_000);
    await app.run(`(document.querySelector('.ofl .ofl-more .onb-lk').click(), true)`);
    const local = `[...document.querySelectorAll('.ofl-more [data-slot=segmented-control-item]')].find((b) => /^Local/.test(b.textContent.trim()))`;
    await app.until(`!!${local}`, 10_000);
    const after = await app.run(`(async () => {
      const frame = () => new Promise(requestAnimationFrame);
      ${local}.click();
      while (${pri}.textContent.trim() !== 'Skip for now') await frame();
      ${pri}.click();
      for (let i = 0; i < 10; i++) await frame();
      return document.querySelector('.ofl-main').dataset.step;
    })()`);
    assert.equal(after, "devices");
    await new Promise((r) => setTimeout(r, 800));
    await app.run(`(${pri}.click(), true)`);
    await at(app, "ready");
  } finally {
    await app.close();
  }
});

test("a field the keyboard came to is a step up in tone, and as it was without it", async (t) => {
  const app = await open(t, NEW);
  try {
    for (const [step, box] of [["welcome", ".ofl-cp"], ["assistant", ".ofl-name"]]) {
      await app.run(`__pill.onboarding.open(${J(step)})`);
      await at(app, step);
      await app.until(`document.activeElement?.id === 'onb-h'`, 5_000);
      const ground = async (kbd) => {
        await app.run(`(${kbd ? `document.documentElement.dataset.kbd = '1'` : `delete document.documentElement.dataset.kbd`}, document.querySelector('.ofl ${box} > input[type=text]').focus(), true)`);
        await new Promise((r) => setTimeout(r, 400));
        assert.equal(await app.run(`document.activeElement === document.querySelector('.ofl ${box} > input[type=text]')`), true, `${step}: the field has the focus`);
        return app.run(`getComputedStyle(document.querySelector('.ofl ${box}')).backgroundColor`);
      };
      // the first screen's hint is read on it, in either theme
      const hint = () => app.run(`(() => {
        const cv = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
        const lum = (c) => { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); return [...cv.getImageData(0, 0, 1, 1).data].slice(0, 3).map((x) => (x /= 255) <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4).reduce((n, x, i) => n + x * [.2126, .7152, .0722][i], 0); };
        const field = document.querySelector('.ofl ${box}');
        const [a, b] = [lum(getComputedStyle(field.querySelector('input'), '::placeholder').color), lum(getComputedStyle(field).backgroundColor)].sort((x, y) => y - x);
        return (a + .05) / (b + .05);
      })()`);
      const rest = await app.run(`getComputedStyle(document.querySelector('.ofl ${box}')).backgroundColor`);
      assert.equal(await ground(false), rest, `${step}: by a pointer`);
      assert.notEqual(await ground(true), rest, `${step}: by the keyboard`);
      if (step === "welcome")
        for (const theme of ["paper", "ink"]) {
          if ((await app.run(`document.querySelector('.scr').dataset.mode`)) !== theme) await press(app, `Switch to ${theme === "paper" ? "light" : "dark"} theme`);
          await app.until(`document.querySelector('.scr').dataset.mode === ${J(theme)}`);
          await ground(true);
          const seen = await hint();
          assert.ok(seen >= 4.5, `the hint in ${theme}: ${seen.toFixed(2)}`);
        }
      await app.run(`(delete document.documentElement.dataset.kbd, true)`);
    }
  } finally {
    await app.close();
  }
});

// Software WebGL is WebGL here, and each picture is ready `ms` after it is first asked for: the page has its turns
// meanwhile, as beside a real chip, so its own timers (Backdrop.tsx `GAUGE_MS`) run against it.
const CHIP = (ms) => `(() => {
  for (const C of [HTMLCanvasElement, OffscreenCanvas]) {
    const own = C.prototype.getContext;
    C.prototype.getContext = function (kind, asked) { return own.call(this, kind, kind === 'webgl2' ? { ...asked, failIfMajorPerformanceCaveat: false } : asked); };
  }
  const P = WebGL2RenderingContext.prototype, own = P.getSyncParameter, since = new WeakMap();
  P.getSyncParameter = function (sync, what) {
    if (what !== this.SYNC_STATUS) return own.call(this, sync, what);
    if (!since.has(sync)) since.set(sync, performance.now());
    return performance.now() - since.get(sync) >= ${ms} ? this.SIGNALED : this.UNSIGNALED;
  };
})()`;
for (const [ms, how] of [[90, "flat"], [0, "drawn"]])
  test(`a device ${how === "flat" ? "too slow to draw them has them flat" : "that keeps up has them drawn"}, by what is measured as the guide opens`, async (t) => {
    const app = await open(t, NEW, { webgl: true, width: 390, height: 844, scale: 1 });
    try {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: CHIP(ms) });
      await app.send("Page.reload");
      await new Promise((r) => setTimeout(r, 500));
      await app.until(`typeof __pill !== 'undefined' && !!__pill.onboarding`, 30_000);
      await app.run(`__pill.onboarding.open('welcome')`);
      await at(app, "welcome");
      await app.until(how === "flat" ? `document.querySelectorAll('.ofl-flat').length === 10` : `document.querySelector('.ofl-cv').hasAttribute('data-on')`, 20_000);
      // and it stays so
      await new Promise((r) => setTimeout(r, 4000));
      assert.deepEqual(await app.run(`[document.querySelectorAll('.ofl-flat').length, document.querySelector('.ofl-cv').hasAttribute('data-on')]`), how === "flat" ? [10, false] : [0, true]);
    } finally {
      await app.close();
    }
  });

test("High Contrast: whatever Pill's theme and the contrast theme's ground, every word and mark is seen and each field has an edge", async (t) => {
  const app = await open(t, NEW, { width: 390, height: 844 });
  try {
    for (const ground of ["dark", "light"]) {
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: ground }] });
      for (const theme of ["ink", "paper"]) {
        await app.run(`__pill.onboarding.open('welcome')`);
        await at(app, "welcome");
        if ((await app.run(`document.querySelector('.scr').dataset.mode`)) !== theme) await press(app, `Switch to ${theme === "paper" ? "light" : "dark"} theme`);
        await app.until(`document.querySelector('.scr').dataset.mode === ${J(theme)}`);
        assert.equal(await app.run(`getComputedStyle(document.querySelector('.ofl .onb-logo .wmk > svg:${ground === "dark" ? "first" : "last"}-child')).display`), "block", `the wordmark on ${ground}, in ${theme}`);
        for (const step of ["welcome", "assistant", "harnesses"]) {
          await app.run(`__pill.onboarding.open(${J(step)})`);
          await at(app, step);
          if (step === "harnesses") {
            await app.until(`!!document.querySelector('.ofl .onb-hr .pg')`, 10_000);
            // open on its sign-in, as it is on arriving once it is added, or by its own button
            await app.run(`document.querySelector('.ofl .onb-hr[data-harness="claude-code"]:not(.open) > .onb-btn')?.click()`);
            await app.until(`!!document.querySelector('.ofl .onb-hr.open .acx-one > .acx-go')`, 20_000);
          }
          await new Promise((r) => setTimeout(r, 900));
          const seen = await app.run(`(() => {
            const probe = document.body.appendChild(document.createElement('i')); probe.style.cssText = 'forced-color-adjust:none;color:Canvas';
            const parts = (c) => (c.match(/[\\d.]+/g) ?? []).map(Number);
            const canvas = parts(getComputedStyle(probe).color); probe.remove();
            const lum = ([r, g, b]) => [r, g, b].map((x) => (x /= 255) <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4).reduce((n, x, i) => n + x * [.2126, .7152, .0722][i], 0);
            // what is under it, each ground laid over the one below: Chrome's Highlight lets some of it through
            const under = (e) => { if (!e) return canvas; const [r, g, b, a = 1] = parts(getComputedStyle(e).backgroundColor); const below = a < 1 ? under(e.parentElement) : canvas; return [r, g, b].map((x, i) => x * a + below[i] * (1 - a)); };
            const faint = [];
            for (const e of document.querySelectorAll('.ofl-bar *, .ofl-pane *')) {
              const said = [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) || e.matches('svg.pg, .onb-ic');
              const r = e.getBoundingClientRect();
              if (!said || r.width < 2 || e.closest('.onb-vh, .wmk')) continue;
              const [a, b] = [lum(parts(getComputedStyle(e).color)), lum(under(e))].sort((x, y) => y - x);
              if ((a + .05) / (b + .05) < 4.5) faint.push([e.className?.baseVal ?? e.className, e.textContent.trim().slice(0, 20), getComputedStyle(e).color]);
            }
            const field = document.querySelector('.ofl :is(.ofl-cp, .ofl-name)');
            return { faint, edge: field ? getComputedStyle(field).borderTopWidth : '1px' };
          })()`);
          assert.deepEqual(seen, { faint: [], edge: "1px" }, `${step} in ${theme}, on ${ground}`);
        }
      }
    }
  } finally {
    await app.close();
  }
});

for (const [name, width, height] of [["desktop", 1440, 900], ["short window", 1280, 640]])
  test(`${name}: scrolled, no word shows through the bar; at rest, each step's first line is whole`, async (t) => {
    const app = await open(t, NEW, { width, height });
    try {
      // Where the words are gone and where they are whole again, as the page draws it, and the bar they go under.
      const fade = `(() => { const m = getComputedStyle(document.querySelector('.ofl-pane')).maskImage; return { mask: m, at: [...m.matchAll(/([\\d.]+)px/g)].map((x) => +x[1]), bar: document.querySelector('.ofl-bar').getBoundingClientRect().bottom }; })()`;
      // Its first line's own box: the text's is taller than the line where the type is set tight, with no ink in what is over.
      const first = `document.querySelector('.ofl-pane .ofl-h').getBoundingClientRect().top`;
      for (const step of ["welcome", "assistant", "harnesses", "devices", "agent", "ready"]) {
        await app.run(`__pill.onboarding.open(${J(step)})`);
        await at(app, step);
        await new Promise((r) => setTimeout(r, 900));
        const f = await app.run(fade);
        assert.match(f.mask, /^linear-gradient\(rgba\(0, 0, 0, 0\) /, step);
        assert.deepEqual(f.at, [f.bar, f.bar + 24], `${step}: ${J(f)}`);
        const top = await app.run(first);
        assert.ok(top >= f.at[1] - 0.5, `${step}: its first line at ${top}, whole from ${f.at[1]}`);
      }
      await app.run(`__pill.onboarding.open('harnesses')`);
      await at(app, "harnesses");
      await app.run(`document.querySelector('.ofl .ofl-more .onb-lk').click()`);
      await app.until(`(() => { const p = document.querySelector('.ofl-pane'); p.scrollTop = p.scrollHeight; return ${first} < document.querySelector('.ofl-bar').getBoundingClientRect().bottom; })()`, 10_000);
    } finally {
      await app.close();
    }
  });

test("only a harness too old for Pill on the machine: Connect still offers Claude and ChatGPT beside it", async (t) => {
  const app = await open(t, NEW);
  try {
    // What the demo had added is gone here too first: a row once in the list stays in it.
    await app.until(`(() => { const p = __pill.the(), ids = p.list({ kind: 'harness', order: [{ field: 'name' }] }); return !!ids && ids.every((id) => (p.row('harness', id)?.state ?? 'available') === 'available'); })()`, 10_000);
    // The guide may have opened by itself: closed, and gone, before it opens anew, or it stays as it was and never asks.
    await app.run(`(() => { __pill.onboarding.close(); const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [{ harness: 'opencode', installed: true, version: '1.4.0', signed_in: null, error: 'OpenCode 2.3.1 or later is required' }] }] }) : read(name, args)); return true; })()`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
    await app.run(`__pill.onboarding.open('harnesses')`);
    await at(app, "harnesses");
    const list = `[...document.querySelectorAll('.ofl .ofl-list:not(.ofl-more):not(.ofl-router) .onb-hr[data-harness]')].map((r) => [r.dataset.harness, r.querySelector('.st2').textContent])`;
    await app.until(`${list}.length >= 3`, 10_000);
    assert.deepEqual(await app.run(list), [["claude-code", "Installs on first use"], ["codex", "Installs on first use"], ["opencode", "Updates on first use"]]);
  } finally {
    await app.close();
  }
});

test("High Contrast: a flat capsule keeps its shape, its body and its cap in their own colours and its name read on it", async (t) => {
  const app = await open(t, NEW);
  const one = `[...document.querySelectorAll('.ofl-flat')].find((x) => getComputedStyle(x).opacity !== '0' && x.textContent.trim() === 'Pill-E')`;
  /** A point on it, so far along it and across it from its middle: it lies at a slant, so by its own transform. */
  const on = (x, y) => `(() => { const e = ${one}, m = new DOMMatrix(getComputedStyle(e).transform), o = getComputedStyle(e).transformOrigin.split(' ').map(parseFloat), p = e.offsetParent.getBoundingClientRect(), v = new DOMPoint(e.offsetWidth * ${x} - o[0], e.offsetHeight * ${y} - o[1]).matrixTransform(m); return [p.left + o[0] + v.x, p.top + o[1] + v.y]; })()`;
  const hex = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  /** The guide opened anew on a contrast theme's ground: the capsule's own colours, and what the screen has in their places. */
  const look = async (ground) => {
    await app.run(`(__pill.onboarding.close(), true)`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: ground }] });
    await app.run(`__pill.onboarding.open('assistant')`);
    await at(app, "assistant");
    await app.until(`!!${one}`, 20_000);
    await new Promise((r) => setTimeout(r, 1200));
    const own = await app.run(`(() => { const s = getComputedStyle(${one}); return { body: s.getPropertyValue('--ofl-body'), cap: s.getPropertyValue('--ofl-cap'), ink: s.getPropertyValue('--ofl-ink') }; })()`);
    const { at: seen, words } = await pixels(app, { at: { body: on(0.3, 0.15), cap: on(0.75, 0.5) }, words: { name: `${one}.querySelector('span')` } });
    return { body: [seen.body, hex(own.body)], cap: [seen.cap, hex(own.cap)], ink: [words.name.ink, rgb(own.ink)] };
  };
  try {
    for (const ground of ["dark", "light"]) {
      const { body, cap, ink } = await look(ground);
      assert.ok(near(...body, 4), `its body on ${ground}: ${J(body)}`);
      assert.ok(near(...cap, 4), `its cap on ${ground}: ${J(cap)}`);
      assert.ok(near(...ink) && contrast(ink[0], body[0]) >= 4.5, `its name on ${ground}: ${J(ink)}`);
    }
    // The control: without the rule the same look finds neither half.
    assert.equal(await app.run(UNRULED), 1, "the one rule taken out");
    const bare = await look("dark");
    assert.ok(!near(...bare.body, 4) && !near(...bare.cap, 4), `without the rule both are gone: ${J(bare)}`);
  } finally {
    await app.close();
  }
});

for (const [name, width, height] of [["phone", 390, 844], ["smallest phone", 360, 640], ["tablet", 834, 1194], ["laptop", 1280, 720]])
  test(`${name}: nothing goes past the side, every control can be reached, and the page's own button is on screen`, async (t) => {
    const app = await open(t, NEW, { width, height });
    try {
      // a finger's sizes on what is held in the hand
      if (width < 1000) await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
      for (const step of ["welcome", "assistant", "harnesses", "devices", "agent", "ready"]) {
        await app.run(`__pill.onboarding.open(${J(step)})`);
        await at(app, step);
        await new Promise((r) => setTimeout(r, 900));
        const seen = await app.run(`(() => {
          const past = [...document.querySelectorAll('.ofl-pane *, .ofl-bar *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 1 && !e.closest('pre, .onb-vh, svg') && (r.left < -1 || r.right > innerWidth + 1); }).map((e) => e.className || e.tagName);
          const pri = document.querySelector('.ofl-acts .onb-btn').getBoundingClientRect();
          return { past: past.slice(0, 5), pri: [pri.top, pri.bottom], h: innerHeight };
        })()`);
        assert.deepEqual(seen.past, [], step);
        // Back keeps its whole width with every step ticked, and nothing in the bar lies over another
        const bar = await app.run(`(() => {
          const ticked = [...document.querySelectorAll('.ofl-st')].map((e) => { if (e.querySelector('.onb-ic')) return null; const t = e.ownerDocument.createElement('span'); t.style.cssText = 'flex:none;width:14px;height:14px'; e.prepend(t); return t; });
          const all = [...document.querySelectorAll('.ofl-bar > button, .ofl-st')].map((e) => e.getBoundingClientRect()).filter((r) => r.width);
          const back = document.querySelector('.ofl-bar > .ofl-ib')?.getBoundingClientRect();
          const steps = document.querySelector('.ofl-steps');
          const out = { whole: !back || Math.abs(back.width - back.height) < .5, over: all.some((r, i) => i && r.left < all[i - 1].right - .5), out: !!steps && steps.scrollWidth > steps.clientWidth + 1, side: all.at(-1).right <= innerWidth + .5 };
          for (const t of ticked) t?.remove();
          return out;
        })()`);
        assert.deepEqual(bar, { whole: true, over: false, out: false, side: true }, `${step}: the bar with every step ticked`);
        assert.ok(seen.pri[0] >= 0 && seen.pri[1] <= seen.h + 1, `${step}: ${J(seen)}`);
      }
    } finally {
      await app.close();
    }
  });
