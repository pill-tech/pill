// The model capability controls and the composer's "by path" chips (`multimodal_input_controls`, src/features.ts) on
// the real hub, in Chrome. The same walk on a Stable hub and a Redpill one told nothing, which offer them, and on each
// told to leave them out: an account's models and their tags, what a model's editor offers (an API provider's
// models have the editor itself by `provider_model_picker`, on each of these hubs; a subscription's have it by this part
// alone), the capabilities of a model being added (a provider being added asks for none), pill-router's models, and files
// pasted for Claude Code. Then a model's capabilities changed in place and kept. Then one page, open all the while, as
// its hub stops offering them, offers them again, and restarts with nothing changed.
//
//   CHROME=… node --test test/multimodal-live.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { openApp } from "./browser.mjs";
import { endCatchUp, holdCatchUp, rowDrawn } from "./catch-up-hold.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { mediaRouter } from "./media-router.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FEATURE = "multimodal_input_controls";
const ON = { PILL_HUB_FEATURES: FEATURE };
const OFF = { PILL_HUB_FEATURES: "none" };
const ACCOUNT = "Anthropic API";
const MODEL = "claude-opus-5-6";
const PLAIN = "claude-haiku-5-5";
const SUBSCRIPTION = "ChatGPT";
const SUBSCRIBED = ["gpt-6-terra", "gpt-6-luna"];
/** A subscription signed in, as the record has one: it names a credential. */
const SIGNED_IN = { name: SUBSCRIPTION, provider: "codex", kind: "sign_in", plan: "Plus", format: "responses", address: "https://chatgpt.com/backend-api/codex", credential: "demo-chatgpt", models: Object.fromEntries(SUBSCRIBED.map((m) => [m, ""])) };
const live = { skip: !process.env.CHROME && "CHROME is not set", timeout: 240_000 };

/** The app on a demo hub started with `env` more, its workspace set up for the walk; `fn(app, thread)`, then all of it closed. */
async function onHub(t, env, opts, fn) {
  const router = await mediaRouter();
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  let app;
  try {
    app = await openApp({ width: 1440, height: 900, ...opts, signal: t.signal });
  } catch (e) {
    router.close();
    throw e;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  try {
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
    const send = async (name, args) => {
      const a = await app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
      assert.equal(a?.ok, true, `${name}: ${J(a)}`);
      return a.output;
    };
    await send("pill_router.connect", { url: router.url });
    await settled(() => Object.keys(rows(app.hub, "workspace")[0]?.pill_router?.models ?? {}).length === 3, "pill-router's three models");
    // The seed's Claude sign-in is signed out: Claude Code runs on an API provider of its own here.
    await send("api_provider.add", { name: ACCOUNT, preset: "anthropic", wire: "anthropic", models: { [MODEL]: "", [PLAIN]: "" }, harnesses: ["claude-code"], verify: false, key: "demo-anthropic-api" });
    await send("harness.set_auth", { harness: "claude-code", mode: "api", provider: ACCOUNT });
    await send("account.set_model", { account: ACCOUNT, model: MODEL, caps: { supports_vision: true, supports_pdf: true } });
    // The demo's gateway is off, so its credential is never sent.
    await send("account.add", SIGNED_IN);
    const thread = (await send("thread.create", { title: "Launch film review", model: MODEL, harness: "claude-code" })).row.id;
    await fn(app, thread);
  } finally {
    await app.close();
    router.close();
  }
}

async function settled(ok, what) {
  for (let i = 0; i < 200; i++) {
    if (ok()) return;
    await sleep(100);
  }
  assert.fail(`never: ${what}`);
}

const entry = (app, model) => rows(app.hub, "account").find((a) => a.name === ACCOUNT)?.catalog?.models?.[model];
const offered = (app) => app.run(`(__pill.the().status.features ?? []).includes('feat:${FEATURE}')`);
const to = (app, hash) => app.run(`(location.hash = ${J(hash)}, true)`);
const PROVIDER = `#/settings/models/provider/${encodeURIComponent(ACCOUNT)}`;
const ROUTER = "#/settings/models/provider/router";
/** What of the media kinds is said among `sel`'s words, in their order. */
const media = (sel) => `[...document.querySelectorAll(${J(sel)})].map((t) => t.textContent.trim()).filter((t) => ['Vision', 'PDF', 'Audio', 'Video'].includes(t))`;
const row = (model) => `[...document.querySelectorAll('.us-page .acx-m')].find((m) => m.querySelector('.u-row-n')?.textContent.trim() === ${J(model)})`;
const tags = (model) => `[...(${row(model)}?.querySelectorAll('.tag') ?? [])].map((t) => t.textContent.trim()).filter((t) => ['Vision', 'PDF', 'Audio', 'Video'].includes(t))`;
const EDITS = `document.querySelectorAll('.us-page [aria-label^="Capabilities of"]').length`;
const CHIPS = `[...document.querySelectorAll('#msg .ich')].map((c) => [c.dataset.file, c.querySelector('.icby')?.textContent ?? '', / sent by path$/.test(c.getAttribute('title') ?? '')])`;

const openProvider = async (app) => {
  await to(app, PROVIDER);
  await app.until(`!!${row(MODEL)} && !!${row(PLAIN)}`, 20_000);
};
/** The subscription's own page, each of its models drawn with its switch: what a row lacks there is held back, not late. */
const SUBSCRIPTION_IN = SUBSCRIBED.map((m) => `!!${row(m)}?.querySelector('[role=switch]')`).join(" && ");
const openSubscription = async (app) => {
  await to(app, `#/settings/models/provider/${encodeURIComponent(SUBSCRIPTION)}`);
  await app.until(SUBSCRIPTION_IN, 20_000);
};
const openRouter = async (app) => {
  await to(app, ROUTER);
  await app.until("document.querySelectorAll('.us-page .pr-models .acx-m').length === 3", 20_000);
};
/** A voice note and a short PDF pasted into the thread's draft, both uploaded. */
const paste = async (app, thread) => {
  await app.run(`(__pill.go({ project: null, screen: { kind: 'thread', id: ${J(thread)} } }), true)`);
  await app.until("!!document.querySelector('#msg')", 20_000);
  await app.run(`(() => {
    const t = document.querySelector('#msg'); t.focus();
    const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r);
    const d = new DataTransfer();
    for (const [name, type, head] of [["voiceover.mp3", "audio/mpeg", "ID3\\x04"], ["storyboard.pdf", "application/pdf", "%PDF-1.7"]]) { const b = new Uint8Array(3000); b.set([...head].map((c) => c.charCodeAt(0))); d.items.add(new File([b], name, { type })); }
    t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
    return true;
  })()`);
  await app.until("document.querySelectorAll('#msg .ich').length === 2 && !document.querySelector('#msg .icsp')", 30_000);
};

/** What the part puts on each screen it is on. */
async function walk(app, thread) {
  const said = { offered: await offered(app) };
  await openProvider(app);
  await sleep(700);
  said.modelTags = await app.run(tags(MODEL));
  said.edits = await app.run(EDITS);
  const edit = `${row(MODEL)}.querySelector('button[aria-label^="Capabilities of"]')`;
  await app.run(`(${edit}.click(), true)`);
  await app.until(`!!${row(MODEL)}.querySelector('.acx-edit .acx-cap')`, 10_000);
  said.editor = await app.run(media(".us-page .acx-m .acx-edit .acx-cap .kl"));
  await app.run(`(${edit}.click(), true)`);
  await app.until("!document.querySelector('.us-page .acx-edit')", 10_000);

  await openSubscription(app);
  await sleep(300);
  said.subscriptionEdits = await app.run(EDITS);

  await openProvider(app);
  await app.run("(() => { const i = document.querySelector('.us-page .acx-addm input'); i.focus(); i.value = 'claude-lab-1'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()");
  await app.until("!!document.querySelector('.us-page .acx-addm details .acx-cap')", 10_000);
  await sleep(300);
  said.addModel = await app.run(media(".us-page .acx-addm .acx-cap .kl"));

  await to(app, "#/settings/models/provider/add");
  const custom = "[...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Custom')";
  await app.until(`!!${custom}`, 20_000);
  await app.run(`(${custom}.click(), true)`);
  await app.until("!!document.querySelector('.us-page form[aria-label=\"Add Custom\"] input[type=password]')", 10_000);
  await sleep(300);
  said.addProvider = await app.run(media('.us-page form[aria-label="Add Custom"] .acx-cap .kl'));

  await openRouter(app);
  await sleep(300);
  said.router = await app.run(`Object.fromEntries([...document.querySelectorAll('.us-page .pr-models .acx-m')].map((m) => [m.querySelector('.u-row-n').textContent.trim(), [...m.querySelectorAll('.tag')].map((t) => t.textContent.trim())]))`);

  await paste(app, thread);
  await sleep(700);
  said.chips = await app.run(CHIPS);
  return said;
}

const HIDDEN = {
  offered: false,
  // As before the part: the PDF the record says it takes is not spoken of.
  modelTags: ["Vision"],
  // An API provider's models are each changed in place on every hub, with no word of PDFs, audio or video.
  edits: 2,
  editor: ["Vision"],
  // A subscription's are changed in place by this part alone.
  subscriptionEdits: 0,
  addModel: ["Vision"],
  addProvider: [],
  router: { "claude-opus-5-6": ["Anthropic"], "gemini-4-neon": ["Chat"], "gpt-6-sol": ["Responses"] },
  chips: [["audio", "", false], ["pdf", "", false]],
};
const SHOWN = {
  offered: true,
  modelTags: ["Vision", "PDF"],
  edits: 2,
  editor: ["Vision", "PDF", "Audio", "Video"],
  subscriptionEdits: 2,
  addModel: ["Vision", "PDF", "Audio", "Video"],
  // A provider is added with no word on what its models can do: that is said a model at a time, on its page.
  addProvider: [],
  router: { "claude-opus-5-6": ["Anthropic", "Vision", "PDF"], "gemini-4-neon": ["Chat", "Vision", "PDF", "Audio", "Video"], "gpt-6-sol": ["Responses", "Vision"] },
  chips: [["audio", "by path", true], ["pdf", "", false]],
};

for (const [name, env, want] of [
  ["a Stable hub shows each", {}, SHOWN],
  ["a Stable hub told to leave it out shows none of it", { PILL_HUB_FEATURES: `-${FEATURE}` }, HIDDEN],
  ["a Redpill hub shows each", { PILL_HUB_REDPILL: "1" }, SHOWN],
  ["a Redpill hub told to leave it out shows none of it", { PILL_HUB_REDPILL: "1", PILL_HUB_FEATURES: `-${FEATURE}` }, HIDDEN],
]) {
  test(name, live, (t) => onHub(t, env, {}, async (app, thread) => assert.deepEqual(await walk(app, thread), want)));
}

test("a model's capabilities changed in place: only what was changed is sent, the hub keeps it, and so does a reload", live, (t) =>
  onHub(t, ON, {}, async (app) => {
    await openProvider(app);
    const had = entry(app, PLAIN).caps ?? {};
    assert.ok(!had.supports_pdf, J(had));
    const cap = (n) => `[...(${row(PLAIN)}?.querySelectorAll('.acx-edit .acx-cap') ?? [])].find((c) => c.querySelector('.kl').textContent.trim() === ${J(n)})?.querySelector('[role=switch]')`;
    await app.run("(() => { const p = __pill.the(); const o = p.send.bind(p); window.__capsSent = []; p.send = (n, a, x) => (n === 'account.set_model' && window.__capsSent.push(a), o(n, a, x)); return true; })()");
    await app.run(`(${row(PLAIN)}.querySelector('[aria-label^="Capabilities of"]').click(), true)`);
    await app.until(`!!${cap("PDF")}`, 10_000);
    assert.equal(await app.run(`${cap("Tools")}.getAttribute('aria-checked')`), String(!!had.supports_tools), "as it stands now");
    assert.equal(await app.run(`${cap("PDF")}.getAttribute('aria-checked')`), "false");
    await app.run(`(${cap("PDF")}.click(), true)`);
    await app.run(`(${row(PLAIN)}.querySelector('.acx-edit').requestSubmit(), true)`);
    await app.until(`!!${row(PLAIN)} && !${row(PLAIN)}.querySelector('.acx-edit')`, 10_000);
    assert.deepEqual(await app.run("window.__capsSent"), [{ account: ACCOUNT, model: PLAIN, caps: { supports_pdf: true } }]);
    await settled(() => entry(app, PLAIN)?.pdf_known === true, "the hub keeps PDF as a member's word");
    assert.deepEqual(entry(app, PLAIN).caps, { ...had, supports_pdf: true }, "nothing else touched");
    await app.renew();
    await app.until(`${tags(PLAIN)}.includes('PDF')`, 30_000);
    await app.run(`(${row(PLAIN)}.querySelector('[aria-label^="Capabilities of"]').click(), true)`);
    await app.until(`${cap("PDF")}?.getAttribute('aria-checked') === 'true'`, 10_000);
  }));

test("a model's editor open on its provider's page stays, with what was changed in it, as another account is added", live, (t) =>
  onHub(t, ON, {}, async (app) => {
    await openProvider(app);
    const pdf = `[...(${row(PLAIN)}?.querySelectorAll('.acx-edit .acx-cap') ?? [])].find((c) => c.querySelector('.kl').textContent.trim() === 'PDF')?.querySelector('[role=switch]')`;
    await app.run(`(${row(PLAIN)}.querySelector('[aria-label^="Capabilities of"]').click(), true)`);
    await app.until(`!!${pdf}`, 10_000);
    await app.run(`(${pdf}.click(), true)`);
    await app.until(`${pdf}?.getAttribute('aria-checked') === 'true'`, 5_000);
    // Watched, not only looked at after: a page put away and drawn again would be back by then, its editor shut.
    await app.run(`(() => {
      const list = document.querySelector('.us-page .acx-models');
      window.__gone = 0;
      new MutationObserver(() => { if (!list.isConnected) window.__gone++; }).observe(document.body, { subtree: true, childList: true });
      return true;
    })()`);
    // An account new to the page comes to its list by name first, its row after. API providers: a harness has one sign-in.
    for (const name of ["Work API", "Home API"]) {
      const a = await app.run(`__pill.the().send("api_provider.add", ${J({ name, preset: "anthropic", wire: "anthropic", models: { [MODEL]: "" }, harnesses: ["claude-code"], verify: false, key: `demo-${name.slice(0, 4).toLowerCase()}` })}).answer`);
      assert.equal(a?.ok, true, J(a));
      await settled(() => rows(app.hub, "account").some((r) => r.name === name), `${name} added`);
      await sleep(700);
    }
    assert.equal(await app.run("window.__gone"), 0, "the page was never drawn again");
    assert.equal(await app.run(`${pdf}?.getAttribute('aria-checked') ?? 'no editor'`), "true", "the editor is as it was left");
  }));

const MODELS = "#/settings/models";
/** The words a page says while the account it is of is on its way. */
const onItsWay = (words) => `[...document.querySelectorAll('.us-page p.us-none[role=status]')].find((p) => p.textContent.trim() === ${J(words)})`;
/** What the page is and says now, for a failure's words. */
const where = (app) => app.run("`${location.hash} ${document.querySelector('.us-page')?.textContent.slice(0, 300) ?? 'no page'}`");
/** `remove()`d while on its own page: it leaves for Models, and the page never says, even for a moment, that it is on its way. */
const leaves = async (app, words, what, remove) => {
  await app.run(`(() => {
    const w = (window.__said = { times: 0 });
    w.stop = new MutationObserver(() => { if (${onItsWay(words)}) w.times++; });
    w.stop.observe(document.body, { subtree: true, childList: true, characterData: true });
    return true;
  })()`);
  await remove();
  await app.until(`location.hash === ${J(MODELS)}`, 10_000).catch(async () => assert.fail(`${what}: its page is not left: ${await where(app)}`));
  await sleep(300);
  assert.equal(await app.run("(window.__said.stop.disconnect(), window.__said.times)"), 0, `${what}: never said to be on its way`);
  assert.equal(await app.run("location.hash"), MODELS, `${what}: left for good`);
};

test("a provider just added says so until its row is in, never put away as its name comes first, never of one since removed, and again of one added anew by its name", live, async (t) => {
  // It lists a model for any key, so the hub takes the one typed.
  const provider = createServer((_req, res) => (res.writeHead(200, { "content-type": "application/json" }), res.end(J({ object: "list", data: [{ id: "lab-model-7", object: "model" }] }))));
  await new Promise((r) => provider.listen(0, "127.0.0.1", r));
  t.after(() => provider.close());
  const NAME = "Lab box";
  await onHub(t, ON, {}, async (app) => {
    // What the copy says of it is held back and let through a step at a time: its name in the list, then its row. Each
    // hook that reads the accounts watches for itself, so the last word to every one of them is kept, and all are told.
    await app.run(`(() => {
      const p = __pill.the(), g = (window.__gate = { name: new Map(), row: new Map(), open: {} });
      const through = (step, fn) => (...a) => (g.open[step] ? fn(...a) : void g[step].set(fn, a));
      const until = (step, fn, stop) => () => (g[step].delete(fn), stop());
      const its = (spec) => spec.kind === 'account';
      const { list, watchList, row, watchRow } = p;
      p.list = (spec) => { const ks = list.call(p, spec); return its(spec) && !g.open.name ? ks?.filter((k) => k !== ${J(NAME)}) : ks; };
      p.watchList = (spec, fn) => { const held = through('name', fn); return its(spec) ? until('name', fn, watchList.call(p, spec, (ks, ...a) => (ks.includes(${J(NAME)}) ? held : fn)(ks, ...a))) : watchList.call(p, spec, fn); };
      const mine = (kind, key) => kind === 'account' && key === ${J(NAME)};
      p.row = (kind, key) => (mine(kind, key) && !g.open.row ? undefined : row.call(p, kind, key));
      p.watchRow = (kind, key, fn) => (mine(kind, key) ? until('row', fn, watchRow.call(p, kind, key, through('row', fn))) : watchRow.call(p, kind, key, fn));
      g.shut = () => ((g.open = {}), true);
      g.let = (step) => { g.open[step] = true; for (const [fn, a] of [...g[step]]) fn(...a); g[step].clear(); return true; };
      return true;
    })()`);
    const ADDING = "Adding provider";
    const adding = onItsWay(ADDING);
    // Added as a person adds it, and waited for on its page while the copy says nothing of it.
    const add = async (what) => {
      await to(app, "#/settings/models/provider/add");
      const custom = "[...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Custom')";
      await app.until(`!!${custom}`, 20_000);
      await app.run(`(${custom}.click(), true)`);
      const form = "document.querySelector('.us-page form[aria-label=\"Add Custom\"]')";
      await app.until(`!!${form}`, 10_000);
      for (const [label, words] of [["Name", NAME], ["Base URL", `http://127.0.0.1:${provider.address().port}`], ["API key", "demo-lab"]]) {
        await app.run(`(() => { const i = [...${form}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)}).querySelector('input'); i.focus(); i.value = ${J(words)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      }
      await app.run(`([...${form}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add').click(), true)`);
      await app.until(`location.hash === '#/settings/models/provider/Lab%20box' && !!${adding} && window.__gate.name.size > 0`, 40_000).catch(async () => assert.fail(`${what}: not waited for on its page: ${await where(app)}`));
    };
    const arrives = async (what) => {
      await app.run("window.__gate.let('row')");
      await app.until(`!${adding} && document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(NAME)} && !!document.querySelector('.us-page .acx-models')`, 10_000).catch(async () => assert.fail(`${what}: its page is not drawn once its row is in: ${await where(app)}`));
    };
    await add("added first");
    await app.run(`(${adding}.__kept = true)`);
    await app.run("window.__gate.let('name')");
    await app.until("window.__gate.row.size > 0", 10_000);
    await sleep(300);
    assert.equal(await app.run(`${adding}?.__kept === true`), true, "the same words, its name in and its row still on its way");
    await arrives("added first");

    // Removed elsewhere while the line was down: gone from the copy before the catch-up ends, and not on its way again.
    await holdCatchUp(app);
    cmd(app.hub, "api_provider.remove", { name: NAME });
    await rowDrawn(app, "account", NAME, false);
    assert.equal(await app.run(`!!${adding}`), false, "one that was here and is gone is not being added");
    await endCatchUp(app);
    await app.until(`location.hash === ${J(MODELS)}`, 10_000);

    // Added again by the same name: on its way as the first was, whatever came of that one.
    await app.run("window.__gate.shut()");
    await add("added again");
    await app.run("window.__gate.let('name')");
    await app.until("window.__gate.row.size > 0", 10_000);
    await sleep(300);
    assert.equal(await app.run(`!!${adding}`), true, "added again: still waited for, its name in and its row on its way");
    await arrives("added again");
    await leaves(app, ADDING, "removed a second time", () => cmd(app.hub, "api_provider.remove", { name: NAME }));
    await rowDrawn(app, "account", NAME, false);

    // Waited for as the hub changes (here its copy gone back, a hub restored): what was added on the last one is not on
    // its way on this one.
    await app.run("window.__gate.shut()");
    await add("added a third time");
    await app.run("(() => { const p = __pill.the(), s = p.status; for (const fn of [...p.statusListeners]) fn({ ...s, rev: s.rev - 1 }); return true; })()");
    await app.until(`location.hash === ${J(MODELS)}`, 10_000).catch(async () => assert.fail(`the hub changed: still waited for: ${await where(app)}`));
  });
});

test("a sign-in link opens its account's page ahead of the row, each time one is added by that name, and one kept from before brings no removed account back", live, (t) =>
  onHub(t, ON, {}, async (app) => {
    const ADDING = "Adding this account…";
    const PAGE = `${MODELS}/provider/${SUBSCRIPTION}`;
    /** The hub's word of a sign-in waiting on the member, as the page's line hears it. */
    const linked = (link) => app.run(`(() => { const p = __pill.the(); for (const fn of [...p.signInListeners]) fn({ account: ${J(SUBSCRIPTION)}, link: ${J(link)} }); return p.signInListeners.size; })()`);
    const remove = () => cmd(app.hub, "account.remove", { account: SUBSCRIPTION });
    // Just added: its page is opened once Models has its row, as with no link it would be gone before that.
    await to(app, MODELS);
    await app.until("!!document.querySelector('.us-page')", 20_000);
    await rowDrawn(app, "account", SUBSCRIPTION);
    await openSubscription(app).catch(async (e) => assert.fail(`its page is not drawn: ${await where(app)}: ${e.message.slice(0, 80)}`));
    assert.ok(await linked("https://auth.example.com/first"), "the page listens for sign-in links");
    await sleep(300);
    await leaves(app, ADDING, "removed", remove);

    for (const time of ["second", "third"]) {
      await linked(`https://auth.example.com/${time}`);
      await app.until(`location.hash === ${J(PAGE)} && !!${onItsWay(ADDING)}`, 10_000).catch(async () => assert.fail(`the ${time} link: not waited for on its page: ${await where(app)}`));
      // Waited for, not only passed through on the way out.
      await sleep(500);
      assert.equal(await app.run(`location.hash === ${J(PAGE)} && !!${onItsWay(ADDING)}`), true, `the ${time} link: still waited for: ${await where(app)}`);
      const a = await app.run(`__pill.the().send("account.add", ${J(SIGNED_IN)}).answer`);
      assert.equal(a?.ok, true, J(a));
      await app.until(`!${onItsWay(ADDING)} && ${SUBSCRIPTION_IN}`, 10_000).catch(async () => assert.fail(`the ${time} link: its page is not drawn once its row is in: ${await where(app)}`));
      await leaves(app, ADDING, `removed after the ${time} link`, remove);
      // Its link is still held: gone to by hand, the page is of an account that is gone.
      await leaves(app, ADDING, `gone to after the ${time} link`, () => to(app, PAGE));
    }
  }));

test("a page left open follows its hub, with no reload: an open editor, its button, the tags and the chips' words go and come back, and a restart that changes nothing never takes the words off", live, (t) =>
  onHub(t, ON, { restartable: true }, async (app, thread) => {
    await app.run("(window.__samePage = true)");
    const back = (on) => app.until(`__pill.the().status.caughtUp === true && (__pill.the().status.features ?? []).includes('feat:${FEATURE}') === ${on}`, 40_000);
    await openProvider(app);
    await app.run(`(${row(MODEL)}.querySelector('[aria-label^="Capabilities of"]').click(), true)`);
    await app.until(`!!${row(MODEL)}.querySelector('.acx-edit')`, 10_000);
    // Marked before the first restart: the same models stay drawn through every reconnect below, told of or not.
    await app.run("(document.querySelector('.us-page .acx-models').__kept = true)");
    const kept = async (what) => assert.equal(await app.run("document.querySelector('.us-page .acx-models')?.__kept === true"), true, `the same models drawn all the while: ${what}`);
    await app.restartHub(undefined, OFF);
    await back(false);
    await app.until(`!!${row(MODEL)} && !document.querySelector('.us-page .acx-edit') && ${EDITS} === 0`, 10_000);
    assert.deepEqual(await app.run(tags(MODEL)), ["Vision"]);
    assert.equal(entry(app, MODEL).caps.supports_pdf, true, "the record is as it was");

    // Offered again while the page is still on it: the buttons are back, and the editor left open does not open by itself.
    const shut = async (what) => {
      // The buttons alone: an editor open is labelled as its button is.
      await app.until("document.querySelectorAll('.us-page button[aria-label^=\"Capabilities of\"]').length === 2", 10_000);
      await sleep(500);
      assert.equal(await app.run("!document.querySelector('.us-page .acx-edit') && !document.querySelector('.us-page [aria-label^=\"Capabilities of\"][aria-expanded=true]')"), true, `the editor stays closed: ${what}`);
    };
    await app.restartHub(undefined, ON);
    await back(true);
    await shut("a reconnect the page is told of");
    await kept("a reconnect the page is told of");

    // The page was told there that it was catching up. Just back from the background it is not (`RESUME_QUIET_MS`, held
    // open here for as long as a restart takes). The same models stay drawn all the while either way, and only the
    // editor's own word can keep it closed.
    const quietly = async (env) => {
      await app.run("(__pill.the().quietUntil = Date.now() + 60_000, true)");
      await app.restartHub(undefined, env);
      await back(env === ON);
    };
    await app.run(`(${row(MODEL)}.querySelector('[aria-label^="Capabilities of"]').click(), true)`);
    await app.until(`!!${row(MODEL)}.querySelector('.acx-edit')`, 10_000);
    await quietly(OFF);
    await app.until(`!document.querySelector('.us-page .acx-edit') && ${EDITS} === 0`, 10_000);
    await quietly(ON);
    await shut("a reconnect the page is not told of");
    await kept("a reconnect the page is not told of");
    await app.run("(__pill.the().quietUntil = -Infinity, true)");
    await app.restartHub(undefined, OFF);
    await back(false);
    await app.until(`${EDITS} === 0`, 10_000);

    await paste(app, thread);
    await sleep(500);
    assert.deepEqual(await app.run(CHIPS), HIDDEN.chips);
    await app.restartHub(undefined, ON);
    await back(true);
    await app.until(`JSON.stringify(${CHIPS}) === ${J(J(SHOWN.chips))}`, 20_000);

    // The hub gone and back with the same parts: the copy catches up again, and the chip says "by path" all the while.
    await app.run(`(() => {
      const f = document.querySelector('form.comp');
      const w = (window.__watch = { least: 1, most: 1, on: true });
      const look = () => { const n = document.querySelectorAll('#msg .icby').length; w.least = Math.min(w.least, n); w.most = Math.max(w.most, n); };
      new MutationObserver(look).observe(f, { subtree: true, childList: true, characterData: true });
      const tick = () => { look(); if (w.on) requestAnimationFrame(tick); };
      tick();
      return true;
    })()`);
    await app.restartHub(undefined, ON);
    await sleep(500);
    await app.until("__pill.the().status.line === 'open' && __pill.the().status.caughtUp === true", 40_000);
    await sleep(1_500);
    const w = await app.run("(window.__watch.on = false, window.__watch)");
    assert.deepEqual([w.least, w.most], [1, 1], J(w));
    assert.deepEqual(await app.run(CHIPS), SHOWN.chips);
    assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");
  }));
