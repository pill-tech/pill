// Your Browser's follow-up minors and the offer's machine guard, against a real hub, driven as a member drives them
// (itm_01MAXQMK95RBD1P68YK0AF2D79, itm_01MAWTH882ECH4H3YF2MDDHSYE):
//
// - An access request (its thread's card, its page, its row in Inbox on a desktop and on a phone), a sign-in ask and an
//   agent's suggestion name a machine as it is called now, never as it was when it was set up; an account stays as it is.
// - Disconnect waits for the profiles: pressed before they have come it does nothing, so no pairing is left behind.
// - Your Browser disconnected takes down what a pairing of its and an earlier Disconnect were refused, and says itself any
//   sign-in that one left behind. A profile's Remove waits as Disconnect does.
// - A card's icon and chevron stand on the first line of a title that wraps, on a phone, an iPad and a desktop, and a
//   request's page has its title whole.
// - Dia disconnected on its own page takes down "Dia is still connected.", and says itself what that one left behind.
// - Chrome disconnected on its own page says "Chrome" while Dia stays connected, "Your Browser" where it is the only one;
//   and goes back to Your Browser's page while another browser there stays connected, from Dia's page too, else to the list.
// - Allow again keeps the label the member gave; a profile with none is given the machine's.
// - Health says "Other browsers" where Dia works and no other browser is paired; alone, Your Browser names nothing. It
//   never goes blank while a first browser added is on its way, and Disconnect waits for that one.
// - An offer never says no machine is connected before the machines have come, and says so once they have and none is.
//   Nor does a connected one's Runs on or its Disconnect say its machine is gone.
//
// A retired integration's refusal is in integrations-removed-row-e2e.test.mjs; "Remove profile" and its toast in
// your-browser-unified-e2e.test.mjs.
//
//   CHROME=… node --test test/integrations-browser-minors-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { openApp } from "./browser.mjs";
import { holdsCalls } from "./integrations-machines.mjs";
import { STUB, recordOf } from "./integrations-stand-in.mjs";
import { DIALOGS, HELD, HUB, J, MAC_OS, STAND_IN, browser, connect, conns, danger, dia, dialogOf, go, hold, holdRows, imessage, letGo, madeId, must, nodeCalled, pageOf, pageText, press, profs, refusedOnceLeft, rows, section, seedAsks, sentOf, settings, signIn, sleep, titleOf, toastsOf, until } from "./integrations-browser-minors-lib.mjs";

const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";
const opts = { skip: why || false };
const step = (what) => console.log(`step: ${what}`);

async function open(t, o = {}) {
  const app = await openApp({ width: 1440, height: 900, plugins: true, studioOs: MAC_OS, signal: t.signal, ...o });
  return { app, studio: nodeCalled(app.hub, "Studio server") };
}
/** The page loaded afresh with the machine's answers stood in for; `held`: a kind of row it is kept waiting for. */
async function load(app, studio, { held = "", stay = false } = {}) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HELD });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: studio?.id, poll: { kind: "pair_status", helper_installed: true, daemon_running: true, browsers: [], detected_browsers: ["chrome", "dia"] }, record: recordOf((k) => rows(app.hub, k)) }) });
  if (held) await hold(app, held);
  if (stay) await app.run(`(sessionStorage.setItem("__toastsStay", "1"), true)`);
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__wbSent)", 30_000);
}

test("a machine renamed since: the request's card, its page, Inbox's row, a sign-in ask and a suggestion say its new name; an account stays", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { im, gh, ask, project, profile } = await seedAsks(app, studio);
    assert.deepEqual([profs(app.hub, "imessage")[0].name, profs(app.hub, "imessage")[0].account_label], ["Studio server", "iMessage on Studio server"], "the record keeps the old name");
    await load(app, studio);
    const cardOf = (id) => app.run(`document.querySelector('details[data-kind="ask"][data-id="${id}"]')?.innerText ?? ''`);
    step("the request in its thread");
    await go(app, { kind: "thread", id: im.thread }, project);
    assert.ok(await until(async () => /use iMessage's Editing Mac profile/.test(await cardOf(im.request)), 20_000), `the card: ${await cardOf(im.request)}`);
    assert.match(await cardOf(im.request), /Profile\s+Editing Mac\s+Level/, "each name once");
    assert.doesNotMatch(await cardOf(im.request), /Studio server/);
    step("the suggestion beside it, connected");
    const SUGGEST = `document.querySelector('details[data-kind="integration_suggest"]')`;
    await app.until(`${SUGGEST}?.dataset.state === "connected"`, 15_000);
    await app.run(`(${SUGGEST}.open || ${SUGGEST}.querySelector('summary').click(), true)`);
    await app.until(`/on Editing Mac/.test(${SUGGEST}.innerText)`, 10_000).catch(async () => assert.fail(await app.run(`${SUGGEST}.innerText`)));
    assert.equal(await app.run(`${SUGGEST}.querySelector('.um-int-made .ue-kid-n')?.innerText`), "iMessage on Editing Mac", "each name once");
    assert.doesNotMatch(await app.run(`${SUGGEST}.innerText`), /Studio server/);
    step("its row in Inbox, and GitHub's");
    await go(app, { kind: "needs" }, project);
    const rowOf = (id) => app.run(`(() => { const r = document.querySelector('li[data-request-id="${id}"]'); return r ? r.innerText + ' ' + [...r.querySelectorAll('[aria-label]')].map((x) => x.getAttribute('aria-label')).join(' ') : ''; })()`);
    assert.ok(await until(async () => /use iMessage's Editing Mac profile/.test(await rowOf(im.request))), `the row: ${await rowOf(im.request)}`);
    assert.doesNotMatch(await rowOf(im.request), /Studio server/);
    assert.match(await rowOf(gh.request), /use GitHub's Northfield profile/);
    step("the sign-in ask");
    await go(app, { kind: "needs", ask }, project);
    const facts = () => app.run(`Object.fromEntries([...document.querySelectorAll('.cnp-kv > div')].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').textContent.trim()]))`);
    assert.ok(await until(async () => (await facts()).Profile, 15_000), "its facts");
    assert.deepEqual([(await facts()).Profile, (await facts()).Account], ["Editing Mac", "iMessage on Editing Mac"]);
    step("renamed again while it is open, then a name and a label of the member's own");
    must(app.hub, "node.rename", { node: studio.id, name: "Office Mac" });
    assert.ok(await until(async () => (await facts()).Profile === "Office Mac" && (await facts()).Account === "iMessage on Office Mac"), J(await facts()));
    must(app.hub, "integration.profile_update", { profile, name: "Venue", account_label: "Client work" });
    assert.ok(await until(async () => (await facts()).Profile === "Venue" && (await facts()).Account === "Client work"), J(await facts()));
    must(app.hub, "integration.profile_update", { profile, name: "Studio server", account_label: "iMessage on Studio server" });
    step("GitHub's account is no machine's");
    await go(app, { kind: "needs", ask: gh.request }, project);
    const page = () => app.run(`document.querySelector('.um-int-rqp')?.innerText ?? ''`);
    assert.ok(await until(async () => /Profile\s+Northfield, GitHub on Northfield/.test(await page())), await page());
    step("granted on its page: its facts keep the name");
    await go(app, { kind: "needs", ask: im.request }, project);
    await app.until(`document.querySelector('.um-int-rqp')?.dataset.ask === ${J(im.request)}`, 10_000);
    await press(app, ".um-int-rqp .akb-acts", /^Grant to /);
    assert.ok(await until(() => rows(app.hub, "integration_access_request").find((r) => r.id === im.request)?.decision === "grant_to_project"), "granted");
    // Read on its page: the device's copy holds open requests alone, so its thread draws no card for one answered in Inbox.
    await app.until(`document.querySelector('.um-int-rqp')?.dataset.state === "answered"`, 20_000);
    assert.ok(await until(async () => /Profile\s+Office Mac\s+Level[\s\S]*You answered\s+Grant to /.test(await page())), await page());
    assert.doesNotMatch(await page(), /Studio server/);
  } finally {
    await app.close();
  }
});

test("on a phone, Inbox's row says the machine's name now too, and a card's icon and chevron stand on its title's first line", opts, async (t) => {
  const { app, studio } = await open(t, { width: 390, height: 844 });
  try {
    const { im, gh, project } = await seedAsks(app, studio);
    await load(app, studio);
    await go(app, { kind: "needs" }, project);
    const rowOf = (id) => app.run(`(() => { const r = document.querySelector('.main.mbi li[data-request-id="${id}"]'); return r ? r.innerText + ' ' + (r.querySelector('.mbi-tick')?.getAttribute('aria-label') ?? '') : ''; })()`);
    assert.ok(await until(async () => (await rowOf(im.request)).match(/use iMessage's Editing Mac profile/g)?.length === 2, 20_000), `its title and its tick: ${await rowOf(im.request)}`);
    assert.doesNotMatch(await rowOf(im.request), /Studio server/);
    assert.match(await rowOf(gh.request), /use GitHub's Northfield profile/);
    step("the request and the suggestion in their thread");
    await go(app, { kind: "thread", id: im.thread }, project);
    const ASK = `document.querySelector('details[data-kind="ask"][data-id="${im.request}"]')`;
    const SUGGEST = `document.querySelector('details[data-kind="integration_suggest"]')`;
    await app.until(`/use iMessage's Editing Mac profile/.test(${ASK}?.innerText ?? '') && ${SUGGEST}?.dataset.state === 'connected'`, 20_000);
    const headOf = (card) => app.run(`(() => {
      const h = ${card}.querySelector('summary');
      const [i, t, c] = ['.ue-card-i', '.ue-card-t', '.ue-chev'].map((s) => h.querySelector(s));
      const [ir, tr, cr] = [i, t, c].map((x) => x.getBoundingClientRect());
      const lh = parseFloat(getComputedStyle(t).lineHeight);
      const first = tr.top + lh / 2;
      return { lines: Math.round(tr.height / lh), icon: Math.abs(ir.top + ir.height / 2 - first), chev: Math.abs(cr.top + cr.height / 2 - first), apart: ir.right <= tr.left && tr.right <= cr.left, tall: h.getBoundingClientRect().height };
    })()`);
    const long = await headOf(ASK);
    assert.ok(long.lines > 1, `its title wraps, or this proves nothing: ${J(long)}`);
    for (const [name, h] of [["the request", long], ["the suggestion", await headOf(SUGGEST)]]) {
      assert.ok(h.icon <= 1 && h.chev <= 1 && h.apart, `${name}: both beside the first line: ${J(h)}`);
      assert.ok(h.tall >= 44, `${name}: a finger's height: ${J(h)}`);
    }
    await app.run(`(${SUGGEST}.open || ${SUGGEST}.querySelector('summary').click(), true)`);
    const NAME = `${SUGGEST}.querySelector('.um-int-made .ue-kid-n')`;
    await app.until(`!!${NAME}?.getClientRects().length`, 5_000);
    assert.deepEqual(await app.run(`[${NAME}.innerText, ${NAME}.scrollWidth <= ${NAME}.clientWidth]`), ["iMessage on Editing Mac", true], "said whole");
    step("the request's own page: its title whole, on as many lines as it takes");
    await go(app, { kind: "needs", ask: im.request }, project);
    const HEAD = `document.querySelector('.um-int-rqp > .pgh h1')`;
    await app.until(`/Editing Mac profile/.test(${HEAD}?.innerText ?? '')`, 15_000);
    const head = await app.run(`(() => { const h = ${HEAD}, r = h.getBoundingClientRect(), a = document.querySelector('.um-int-rqp > .pgh .akv-acts').getBoundingClientRect(), m = document.querySelector('.um-int-rqp .akv-m').getBoundingClientRect(); return { lines: Math.round(r.height / parseFloat(getComputedStyle(h).lineHeight)), whole: h.scrollWidth <= h.clientWidth && h.scrollHeight <= h.clientHeight + 1, clear: (r.right <= a.left || r.top >= a.bottom - 0.5) && r.bottom <= m.top + 0.5, sideways: document.documentElement.scrollWidth - innerWidth }; })()`);
    assert.ok(head.lines > 1, `it wraps, or this proves nothing: ${J(head)}`);
    assert.deepEqual([head.whole, head.clear, head.sideways], [true, true, 0], `cut nowhere, over nothing: ${J(head)}`);
  } finally {
    await app.close();
  }
});

test("on an iPad and a desktop a card's icon and chevron stand on its title's first line, a one-line head as it was, and a request's page has its title whole", opts, async (t) => {
  // Launched with a mouse, which Chrome loses once touch has been on: the desktop is looked at first.
  const { app, studio } = await open(t, { hover: true });
  try {
    const { hub } = app;
    const project = app.world.projects[0];
    connect(hub, "github", studio);
    must(hub, "integration.profile_add", { integration_id: "github", name: "Northfield release engineering", slug: "release", account_label: "northfield-release", capability_tier: "standard" });
    signIn(hub);
    const thread = madeId(must(hub, "thread.create", { project, title: "Release notes", harness: "claude-code" }));
    must(hub, "thread.send", { thread, text: "show me integrations github release" });
    const request = await until(() => rows(hub, "integration_access_request").find((r) => r.thread === thread), 60_000);
    assert.ok(request?.profile, `the thread's agent asked for the one profile: ${J(request)}`);
    for (const [at, width, height, finger] of [["a desktop", 1440, 900, false], ["an iPad", 834, 1194, true]]) {
      step(at);
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await load(app, studio);
      assert.deepEqual(await app.run(`["(any-hover: hover)", "(pointer: coarse)"].map((q) => matchMedia(q).matches)`), finger ? [false, true] : [true, false], `${at}: its pointer`);
      await go(app, { kind: "thread", id: thread }, project);
      const ASK = `document.querySelector('details[data-kind="ask"][data-id="${request.id}"]')`;
      const SUGGEST = `document.querySelector('details[data-kind="integration_suggest"]')`;
      await app.until(`/release engineering profile/.test(${ASK}?.innerText ?? '') && !!${SUGGEST}?.getClientRects().length`, 20_000);
      const headOf = (card) => app.run(`(() => {
        const h = ${card}.querySelector('summary');
        const [hr, ir, tr, cr] = [h, ...['.ue-card-i', '.ue-card-t', '.ue-chev'].map((s) => h.querySelector(s))].map((x) => x.getBoundingClientRect());
        const lh = parseFloat(getComputedStyle(h.querySelector('.ue-card-t')).lineHeight), first = tr.top + lh / 2, mid = (r) => r.top + r.height / 2;
        return { lines: Math.round(tr.height / lh), icon: Math.abs(mid(ir) - first), chev: Math.abs(mid(cr) - first), apart: ir.right <= tr.left && tr.right <= cr.left, over: tr.top - hr.top, under: hr.bottom - tr.bottom, tall: hr.height };
      })()`);
      const [long, short] = [await headOf(ASK), await headOf(SUGGEST)];
      assert.equal(short.lines, 1, `a title of one line beside it: ${J(short)}`);
      if (finger) assert.ok(long.lines > 1, `its title wraps, or this proves nothing: ${J(long)}`);
      for (const [name, h] of [["the request", long], ["the suggestion", short]]) {
        assert.ok(h.icon <= 1 && h.chev <= 1 && h.apart, `${at}, ${name}: both beside the first line: ${J(h)}`);
        assert.ok(Math.abs(h.over - h.under) <= 0.5 && Math.abs(h.over - short.over) <= 0.5, `${at}, ${name}: as far from its top as one line is: ${J(h)}`);
      }
      assert.equal(short.tall, finger ? 44 : 32, `${at}: one line is as tall as it was, and in its middle: ${J(short)}`);
      step(`${at}: the request's own page`);
      await go(app, { kind: "needs", ask: request.id }, project);
      const TITLE = `document.querySelector('.um-int-rqp .akv-tr h1')`;
      await app.until(`/release engineering profile/.test(${TITLE}?.innerText ?? '')`, 15_000);
      const title = await app.run(`(() => { const h = ${TITLE}, s = getComputedStyle(h), r = h.getBoundingClientRect(), lh = parseFloat(s.lineHeight), pad = parseFloat(s.paddingTop); const b = [...document.querySelectorAll('.um-int-rqp .akv-tr > .akv-acts > *')].filter((x) => x.getClientRects().length).map((x) => x.getBoundingClientRect()); return { lines: Math.round((r.height - 2 * pad) / lh), whole: h.scrollWidth <= h.clientWidth && h.scrollHeight <= h.clientHeight + 1, acts: b.map((x) => +(x.top + x.height / 2 - (r.top + pad + lh / 2)).toFixed(2)), clear: b.every((x) => r.right <= x.left), sideways: document.documentElement.scrollWidth - innerWidth }; })()`);
      if (finger) assert.ok(title.lines > 1, `it wraps, or this proves nothing: ${J(title)}`);
      assert.deepEqual([title.whole, title.clear, title.sideways], [true, true, 0], `cut nowhere, over nothing: ${J(title)}`);
      assert.ok(title.acts.length && title.acts.every((d) => Math.abs(d) <= 1), `${at}: its actions on its first line: ${J(title)}`);
    }
  } finally {
    await app.close();
  }
});

test("Disconnect waits for the profiles, on Your Browser and on any other: then every pairing and sign-in goes first", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { hub } = app;
    connect(hub, "your-browser", studio);
    browser(hub, studio, "Chrome", "chrome-e2e");
    connect(hub, "dia", studio);
    dia(hub, studio);
    connect(hub, "imessage", studio);
    imessage(hub, studio, "mac-1");
    signIn(hub);
    const project = app.world.projects[0];
    const only = (id) => must(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: id, all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: profs(hub, id)[0].id, max_capability_tier: "standard" }] });
    for (const id of ["your-browser", "imessage"]) only(id);
    /** What the project's row of Access says at its end; null where it has none. */
    const given = () => app.run(`(() => { const r = document.querySelector('[data-acc-place=${J(project)}]'); return r ? (r.querySelector('.us-row-v')?.innerText ?? '') : null; })()`);
    await load(app, studio, { held: "integration_profile" });
    for (const [title, id] of [["Your Browser", "your-browser"], ["iMessage", "imessage"]]) {
      await pageOf(app, title, id);
      assert.ok(await until(() => danger(app)), `${title}: its last button`);
      assert.deepEqual(await danger(app), { says: `Disconnect ${title}`, off: true }, `${title}: not to be pressed yet, and called what it will be`);
      assert.doesNotMatch(await section(app, "Profiles"), /Dia|Disconnected|not allowed|None paired/, `${title}: nothing said of a profile that has not come`);
      assert.ok(await until(async () => (await given()) !== null), `${title}: the project's row`);
      assert.equal(await given(), "", `${title}: given one that has not come, never No access`);
      assert.doesNotMatch(await section(app, "Runs on"), /Other browsers/, title);
      await app.run(`(document.querySelector('.us-page .us-danger button').click(), true)`);
      await sleep(400);
      assert.equal(await dialogOf(app), "", `${title}: nothing opens`);
    }
    await pageOf(app, "Your Browser", "your-browser");
    await letGo(app);
    assert.ok(await until(async () => (await danger(app))?.off === false), "the profiles have come");
    assert.match(await section(app, "Profiles"), /Dia\s+Studio server\s+Standard/);
    assert.equal(await given(), "Chrome, standard");
    assert.match(await section(app, "Runs on"), /Chrome[^]*Dia/);
    step("a profile's Remove, with the line behind: one of two is never taken for the last");
    const OK = `[...document.querySelectorAll('.u-confirm .u-sheet-f button')].at(-1)`;
    await pageOf(app, "Studio server", "imessage", "mac-1");
    assert.ok(await until(async () => (await danger(app))?.off === false), "its button");
    await app.run("globalThis.__wbBehind(true)");
    assert.ok(await until(async () => (await danger(app))?.off === true), "not to be pressed while it is behind");
    await app.run("globalThis.__wbBehind(false)");
    assert.ok(await until(async () => (await danger(app))?.off === false), "caught up");
    await press(app, ".us-page", /^Disconnect iMessage$/);
    assert.ok(await until(() => dialogOf(app)), "the dialog opens");
    await app.run("globalThis.__wbBehind(true)");
    await app.until(`${OK}.getAttribute('aria-disabled') === 'true'`, 5_000);
    await app.run(`(${OK}.click(), true)`);
    await sleep(400);
    assert.deepEqual([(await sentOf(app, "integration.disconnect")).length, (await sentOf(app, "integration.profile_remove")).length], [0, 0], "nothing sent");
    await app.run("globalThis.__wbBehind(false)");
    await press(app, DIALOGS, /^Cancel$/);
    assert.ok(await until(async () => !(await dialogOf(app))), "closed");
    await pageOf(app, "Your Browser", "your-browser");
    await press(app, ".us-page", /^Disconnect Your Browser$/);
    assert.ok(await until(async () => /This disconnects Chrome and Dia on Studio server/.test(await dialogOf(app))), await dialogOf(app));
    step("the line behind with the dialog open: the press waits");
    await app.run("globalThis.__wbBehind(true)");
    await app.until(`${OK}.getAttribute('aria-disabled') === 'true'`, 5_000);
    await app.run(`(${OK}.click(), true)`);
    await sleep(400);
    assert.deepEqual([(await sentOf(app, "integration.disconnect")).length, conns(hub, "dia").length], [0, 1], "nothing sent");
    await app.run("globalThis.__wbBehind(false)");
    await app.until(`${OK}.getAttribute('aria-disabled') !== 'true'`, 5_000);
    await press(app, DIALOGS, /^Disconnect$/);
    assert.ok(await until(() => !conns(hub, "your-browser").length && !conns(hub, "dia").length), "both gone");
    const sent = (await app.run("globalThis.__wbSent")).filter((s) => !s.refused);
    const at = (name, ok) => sent.findIndex((s) => s.name === name && ok(s.args));
    const revoked = at("integration.extension_pair", (a) => a.step === "revoke" && a.browser_id === "chrome-e2e");
    assert.ok(revoked >= 0 && revoked < at("integration.disconnect", () => true), "Chrome's pairing revoked before its connection goes");
    assert.equal(sent.filter((s) => s.name === "integration.profile_secret_clear").length, 2, "each one's sign-in forgotten on its machine");
  } finally {
    await app.close();
  }
});

test("Your Browser disconnected is one toast: what was refused before goes, and what an earlier one left behind is said in it", opts, async (t) => {
  const { app, studio } = await open(t);
  const WHY = "The hub refused it (e2e).";
  try {
    const { hub } = app;
    connect(hub, "your-browser", studio);
    browser(hub, studio, "Chrome", "chrome-e2e");
    // Beside it, so that Chrome's last button is Revoke, not Disconnect.
    const brave = browser(hub, studio, "Brave", "brave-e2e");
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    await load(app, studio, { stay: true });
    step("Chrome's Revoke refused with its page left: a toast");
    await pageOf(app, "Chrome", "your-browser", "chrome");
    await refusedOnceLeft(app, /^Revoke pairing$/, /^Revoke$/, "integration.profile_remove", WHY);
    const PAIRING = "Chrome's pairing not revoked.";
    assert.ok(await until(async () => (await toastsOf(app)).includes(PAIRING)), await toastsOf(app));
    step("then, Brave gone, Your Browser's Disconnect refused for Dia, its page left: Chrome went, and left its sign-in behind");
    must(hub, "integration.profile_remove", { profile: brave });
    await app.run(`(globalThis.__wbFail = { "integration.profile_secret_clear": "Studio server is not connected" }, globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(hub, "dia")[0].id)} }, true)`);
    await pageOf(app, "Your Browser", "your-browser");
    assert.ok(await until(async () => /Chrome/.test(await section(app, "Profiles")) && !/Brave/.test(await section(app, "Profiles"))), await section(app, "Profiles"));
    await refusedOnceLeft(app, /^Disconnect Your Browser$/, /^Disconnect$/, "integration.disconnect");
    const LEFT = "Chrome's sign-in is still on Studio server, which is not connected.";
    const STANDS = `Chrome is disconnected. Dia is still connected. ${LEFT}`;
    assert.ok(await until(async () => (await toastsOf(app)).includes(STANDS)), `how things stand, and what stayed behind: ${await toastsOf(app)}`);
    assert.ok(await until(async () => !(await toastsOf(app)).includes(PAIRING), 3_000), `Chrome has gone, and so has what its Revoke was refused: ${await toastsOf(app)}`);
    step("refused again, its page left again: the toast in its place still says what Chrome left");
    await app.run(`(globalThis.__wbFail = {}, globalThis.__wbRefuse = {}, true)`);
    await pageOf(app, "Your Browser", "your-browser");
    await refusedOnceLeft(app, /^Disconnect Your Browser$/, /^Disconnect$/, "integration.disconnect", "Dia is being updated");
    assert.ok(await until(async () => (await toastsOf(app)).includes(`${STANDS} Dia is being updated.`)), await toastsOf(app));
    assert.equal((await toastsOf(app)).split("still connected").length, 2, "one toast, not two");
    step("Dia's own refused too, then Your Browser's done");
    await app.run(`(globalThis.__wbFail = {}, true)`);
    await pageOf(app, "Dia", "dia", "dia");
    await refusedOnceLeft(app, /^Disconnect Dia$/, /^Disconnect$/, "integration.disconnect", WHY);
    const DIAS = "Dia did not disconnect.";
    assert.ok(await until(async () => (await toastsOf(app)).includes(DIAS)), `by its page's own name: ${await toastsOf(app)}`);
    await app.run(`(globalThis.__wbFail = {}, true)`);
    await pageOf(app, "Your Browser", "your-browser");
    await press(app, ".us-page", /^Disconnect Your Browser$/);
    await press(app, DIALOGS, /^Disconnect$/);
    assert.ok(await until(async () => (await toastsOf(app)).includes(`Your Browser disconnected ${LEFT}`)), `what is still true is said in it: ${await toastsOf(app)}`);
    assert.ok(await until(async () => !/did not disconnect|still connected/.test(await toastsOf(app)), 3_000), `nothing that no longer holds: ${await toastsOf(app)}`);
    assert.equal(await app.run(`document.querySelectorAll('.u-toast-item:not([data-leaving])').length`), 1, "one toast");
  } finally {
    await app.close();
  }
});

test("Dia gone by its own page takes down what Your Browser's Disconnect said of it, and says what that one left behind", opts, async (t) => {
  const { app, studio } = await open(t);
  const LEFT = "Chrome's sign-in is still on Studio server, which is not connected.";
  try {
    const { hub } = app;
    /** Your Browser's Disconnect stopped at Dia, its page left: Chrome gone, its sign-in left behind or not. */
    const stopped = async (left) => {
      connect(hub, "your-browser", studio);
      browser(hub, studio, "Chrome", "chrome-e2e");
      if (!conns(hub, "dia").length) {
        connect(hub, "dia", studio);
        dia(hub, studio);
      }
      signIn(hub);
      await load(app, studio, { stay: true });
      await app.run(`(globalThis.__wbFail = ${left ? `{ "integration.profile_secret_clear": "Studio server is not connected" }` : "{}"}, globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(hub, "dia")[0].id)} }, true)`);
      await pageOf(app, "Your Browser", "your-browser");
      await refusedOnceLeft(app, /^Disconnect Your Browser$/, /^Disconnect$/, "integration.disconnect");
      assert.ok(await until(async () => (await toastsOf(app)).includes("Chrome is disconnected. Dia is still connected.")), await toastsOf(app));
      await app.run(`(globalThis.__wbFail = {}, globalThis.__wbRefuse = {}, true)`);
      await pageOf(app, "Dia", "dia", "dia");
      assert.match(await toastsOf(app), /still connected/, "there until Dia goes");
      await press(app, ".us-page", /^Disconnect Dia$/);
      await press(app, DIALOGS, /^Disconnect$/);
      assert.ok(await until(() => !conns(hub, "dia").length), "Dia gone");
    };
    step("nothing left behind: Dia's own toast alone");
    await stopped(false);
    assert.ok(await until(async () => (await toastsOf(app)).trim() === "Dia disconnected"), await toastsOf(app));
    step("Chrome's sign-in left behind: said in it");
    await stopped(true);
    assert.ok(await until(async () => (await toastsOf(app)).trim() === `Dia disconnected ${LEFT}`), await toastsOf(app));
    assert.equal(await app.run(`document.querySelectorAll('.u-toast-item:not([data-leaving])').length`), 1, "one toast");
  } finally {
    await app.close();
  }
});

test("Chrome disconnected on its own page with Dia still connected goes by its own name; alone, it is Your Browser that goes", opts, async (t) => {
  const { app, studio } = await open(t);
  const ONLY = /Chrome is its only browser\./;
  try {
    const { hub } = app;
    connect(hub, "your-browser", studio);
    browser(hub, studio, "Chrome", "chrome-e2e");
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    await load(app, studio, { stay: true });
    step("Dia connected beside it: the button, its confirm, a refusal and the end all say Chrome");
    await pageOf(app, "Chrome", "your-browser", "chrome");
    assert.ok(await until(async () => (await danger(app))?.off === false), "the profiles have come");
    assert.equal((await danger(app)).says, "Disconnect Chrome");
    await press(app, ".us-page", /^Disconnect Chrome$/);
    assert.ok(await until(async () => /^Disconnect Chrome\?\s+Agents can no longer use Chrome on Studio server/.test(await dialogOf(app))), await dialogOf(app));
    assert.doesNotMatch(await dialogOf(app), /only browser|Your Browser/);
    await press(app, DIALOGS, /^Cancel$/);
    assert.ok(await until(async () => !(await dialogOf(app))), "closed");
    await refusedOnceLeft(app, /^Disconnect Chrome$/, /^Disconnect$/, "integration.disconnect", "The hub refused it (e2e).");
    assert.ok(await until(async () => (await toastsOf(app)).includes("Chrome did not disconnect.")), await toastsOf(app));
    await app.run(`(globalThis.__wbFail = {}, true)`);
    await pageOf(app, "Chrome", "your-browser", "chrome");
    await press(app, ".us-page", /^Disconnect Chrome$/);
    await press(app, DIALOGS, /^Disconnect$/);
    assert.ok(await until(() => !conns(hub, "your-browser").length), "Chrome gone");
    assert.ok(await until(async () => (await toastsOf(app)).trim() === "Chrome disconnected"), `alone, its refusal gone: ${await toastsOf(app)}`);
    assert.equal(conns(hub, "dia").length, 1, "Dia still connected");
    assert.ok(await until(async () => (await titleOf(app)) === "Your Browser"), `back to the page Dia is still on: ${await titleOf(app)}`);
    assert.ok(await until(async () => /Dia/.test(await section(app, "Profiles")) && !/Chrome/.test(await section(app, "Profiles"))), await section(app, "Profiles"));
    step("Dia gone too, Chrome paired again: the only one, so Your Browser goes with it");
    must(hub, "integration.disconnect", { connection: conns(hub, "dia")[0].id });
    connect(hub, "your-browser", studio);
    browser(hub, studio, "Chrome", "chrome-e2e");
    signIn(hub);
    await load(app, studio, { stay: true });
    await pageOf(app, "Chrome", "your-browser", profs(hub, "your-browser")[0].slug);
    await press(app, ".us-page", /^Disconnect Your Browser$/);
    assert.ok(await until(async () => /^Disconnect Your Browser\?/.test(await dialogOf(app)) && ONLY.test(await dialogOf(app))), await dialogOf(app));
    await press(app, DIALOGS, /^Disconnect$/);
    assert.ok(await until(async () => (await toastsOf(app)).trim() === "Your Browser disconnected"), await toastsOf(app));
    assert.ok(await until(async () => (await titleOf(app)) === "Integrations"), `none left there, so the list: ${await titleOf(app)}`);
    step("Dia's own page with Chrome connected: back to Your Browser's too, Chrome still on it");
    connect(hub, "your-browser", studio);
    browser(hub, studio, "Chrome", "chrome-e2e");
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    await load(app, studio, { stay: true });
    await pageOf(app, "Dia", "dia", profs(hub, "dia")[0].slug);
    await press(app, ".us-page", /^Disconnect Dia$/);
    await press(app, DIALOGS, /^Disconnect$/);
    assert.ok(await until(async () => (await toastsOf(app)).trim() === "Dia disconnected"), await toastsOf(app));
    assert.ok(await until(async () => (await titleOf(app)) === "Your Browser"), await titleOf(app));
    assert.ok(await until(async () => /Chrome/.test(await section(app, "Profiles")) && !/Dia/.test(await section(app, "Profiles"))), await section(app, "Profiles"));
  } finally {
    await app.close();
  }
});

test("Allow again on iMessage keeps the label the member gave; one with none is given its machine's", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { hub } = app;
    connect(hub, "imessage", studio);
    const own = imessage(hub, studio, "own", { name: "Work", account_label: "Client work" });
    const bare = imessage(hub, studio, "bare", { name: "Second", account_label: undefined });
    await load(app, studio);
    await pageOf(app, "iMessage", "imessage");
    const labelOf = (id) => profs(hub, "imessage").find((p) => p.id === id).account_label ?? "";
    for (const [id, label, writes] of [[own, "Client work", 0], [bare, "iMessage on Studio server", 1]]) {
      const from = (await sentOf(app, "integration.profile_update")).length;
      await app.run(`(__pill.integrations.openSetup({ integration: "imessage", again: ${J(id)} }), true)`);
      await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/, 20_000);
      assert.ok(await until(async () => (await toastsOf(app)).includes("iMessage is allowed again") && !(await app.run(`!!document.querySelector('.um-int-sheet')`)), 20_000), `allowed: ${await toastsOf(app)} ${await dialogOf(app)}`);
      await sleep(400);
      assert.equal(labelOf(id), label);
      assert.equal((await sentOf(app, "integration.profile_update")).slice(from).filter((s) => "account_label" in s.args).length, writes, `${label}: written ${writes ? "once" : "never"}`);
      await app.run(`([...document.querySelectorAll('.u-toast-item button[aria-label="Dismiss"], .u-toast-item .u-toast-x')].forEach((b) => b.click()), true)`);
      await until(async () => !(await toastsOf(app)).includes("allowed again"), 12_000);
    }
  } finally {
    await app.close();
  }
});

test("Health where no other browser is paired: Other browsers beside a Dia that works, and nothing named without one", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { hub } = app;
    connect(hub, "your-browser", studio);
    await load(app, studio);
    await pageOf(app, "Your Browser", "your-browser");
    assert.ok(await until(async () => /Not paired/.test(await section(app, "Health"))), await section(app, "Health"));
    assert.doesNotMatch(await section(app, "Health"), /Affects/, "it is all the page is about");
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    // Both read at once: what Dia brings comes a change at a time.
    assert.ok(await until(async () => /Status\s+Not paired\s+Disconnected\s+Affects\s+Other browsers/.test(await section(app, "Health"))), await section(app, "Health"));
    browser(hub, studio, "Chrome", "chrome-e2e");
    signIn(hub);
    assert.ok(await until(async () => /Status\s+Connected/.test(await section(app, "Health"))), await section(app, "Health"));
    assert.doesNotMatch(await section(app, "Health"), /Affects/);
  } finally {
    await app.close();
  }
});

test("Dia added while Your Browser is open with none paired: Health never goes blank while Dia's row is on its way, and Disconnect waits for it", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { hub } = app;
    connect(hub, "your-browser", studio);
    await load(app, studio, { held: "integration_profile" });
    await pageOf(app, "Your Browser", "your-browser");
    assert.ok(await until(async () => /Last checked/.test(await section(app, "Health"))), "the page is drawn");
    await sleep(500);
    assert.doesNotMatch(await pageText(app), /Not paired|None paired yet|Pair browser|Not yet/, "nothing said to be missing before the first load");
    await letGo(app);
    assert.ok(await until(async () => /Status\s+Not paired/.test(await section(app, "Health"))), await section(app, "Health"));
    assert.ok(await until(async () => (await danger(app))?.off === false), "the profiles have come");
    // Every word Health says from here, at every change of the page.
    await app.run(`(() => {
      const said = (globalThis.__healthSaid = []);
      const read = () => { const s = document.querySelector('section[data-sec-name="Health"]')?.innerText ?? ""; if (said.at(-1) !== s) said.push(s); };
      read();
      new MutationObserver(read).observe(document, { childList: true, subtree: true, characterData: true });
      return true;
    })()`);
    step("Dia's key has come, its row has not");
    await holdRows(app);
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    assert.ok(await until(() => app.run("globalThis.__lateHeld()")), "its row is on its way, or this proves nothing");
    assert.ok(await until(async () => /Status\s+Not paired\s+Disconnected\s+Affects\s+Other browsers/.test(await section(app, "Health"))), await section(app, "Health"));
    assert.ok(await until(async () => (await danger(app))?.off === true), "Disconnect waits for it");
    step("its row comes");
    await letGo(app);
    assert.ok(await until(async () => /Dia/.test(await section(app, "Profiles"))), await section(app, "Profiles"));
    assert.ok(await until(async () => (await danger(app))?.off === false), "and can be pressed again");
    const said = await app.run("globalThis.__healthSaid");
    assert.ok(said.length > 1, `it was read as it changed: ${J(said)}`);
    for (const s of said) assert.match(s, /Status\s+Not paired[\s\S]*Last checked\s+\S/, J(said));
  } finally {
    await app.close();
  }
});

/** The offer's one way in: whether it waits, and whether it is one that can be pressed (`um-int-connect`). */
const wayIn = (app) => app.run(`(() => { const b = document.querySelector('.us-page .um-int-intro-act .u-btn'); return b ? { off: b.disabled, ready: b.classList.contains('um-int-connect') } : null; })()`);

test("an offer never says no machine is connected before the machines have come; connected, none is said to be gone", opts, async (t) => {
  const { app, studio } = await open(t);
  try {
    const { hub } = app;
    connect(hub, "imessage", studio);
    imessage(hub, studio, "mac-1", { name: "Work" });
    connect(hub, "github", studio);
    must(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard" });
    signIn(hub);
    // Open to other machines: the demo's machine says it cannot be, and why is then said in the line's place.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: holdsCalls([studio.id]) });
    await load(app, studio, { held: "node" });
    for (const [title, id] of [["AWS", "aws"], ["Your Browser", "your-browser"]]) {
      await pageOf(app, title, id);
      assert.ok(await until(() => section(app, "What runs")), `${title}: the page is drawn`);
      await sleep(500);
      assert.doesNotMatch(await pageText(app), /needs a connected|Add a machine/, title);
      assert.deepEqual(await wayIn(app), { off: true, ready: false }, `${title}: its way in stands there, not to be pressed yet`);
    }
    await pageOf(app, "iMessage", "imessage");
    assert.ok(await until(() => section(app, "Runs on")), "its page is drawn");
    for (const name of ["Runs on", "Profiles"]) assert.doesNotMatch(await section(app, name), /that is gone/, name);
    await pageOf(app, "GitHub", "github");
    assert.ok(await until(async () => /It always runs on its machine\./.test(await section(app, "Runs on"))), await section(app, "Runs on"));
    assert.doesNotMatch(await pageText(app), /that is gone/, "nor anywhere on it");
    await press(app, ".us-page", /^Disconnect GitHub$/);
    assert.ok(await until(async () => /Its sign-in is removed from its machine\./.test(await dialogOf(app))), await dialogOf(app));
    await press(app, DIALOGS, /^Cancel$/);
    assert.ok(await until(async () => !(await dialogOf(app))), "closed");
    await pageOf(app, "AWS", "aws");
    const top = () => app.run(`document.querySelector('.us-page section[data-sec-name="What runs"]').getBoundingClientRect().top`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    assert.ok(await until(() => app.run(`document.documentElement.dataset.uAt === 'phone'`)), "a phone's layout");
    await sleep(400);
    const was = await top();
    /** How it is painted: its fill kept off the borders that make up a finger's 44. */
    const painted = () => app.run(`(() => { const b = document.querySelector('.us-page .um-int-intro-act .u-btn'), s = getComputedStyle(b); return { tall: b.getBoundingClientRect().height - parseFloat(s.borderTopWidth) - parseFloat(s.borderBottomWidth), reach: b.getBoundingClientRect().height, dim: s.opacity, fill: s.backgroundColor }; })()`);
    const waits = await painted();
    assert.deepEqual([waits.tall, waits.reach, waits.dim], [40, 44, "1"], `the height of every button as wide as the page, never dimmed: ${J(waits)}`);
    await letGo(app);
    assert.ok(await until(() => app.run(`!!document.querySelector('.us-page .um-int-connect')`)), "Connect, once a machine that can keep it has come");
    assert.deepEqual(await wayIn(app), { off: false, ready: true });
    assert.equal(await top(), was, "nothing under it has moved");
    const live = await painted();
    assert.deepEqual([live.tall, live.reach], [40, 44], J(live));
    assert.notEqual(live.fill, waits.fill, "the page's one bright fill only once it can be pressed");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.deepEqual(await app.run("globalThis.__stuckSaid"), [], "never said, at any change of the page");
    await pageOf(app, "iMessage", "imessage");
    assert.ok(await until(async () => /Work\s+Studio server/.test(await section(app, "Profiles"))), await section(app, "Profiles"));
  } finally {
    await app.close();
  }
});

test("an offer no connected machine can keep says so once they have come, with the way to add one", opts, async (t) => {
  const { app } = await open(t, { studioOs: "Ubuntu 24.04" });
  try {
    await load(app, null, { held: "node" });
    await pageOf(app, "iMessage", "imessage");
    assert.ok(await until(() => section(app, "What runs")), "the page is drawn");
    await sleep(500);
    assert.deepEqual(await app.run("globalThis.__stuckSaid"), [], "not before they have come");
    await letGo(app);
    assert.ok(await until(async () => /iMessage needs a connected Mac\./.test(await pageText(app))), await pageText(app));
    assert.equal(await app.run(`!!document.querySelector('.us-page .um-int-connect')`), false, "no Connect");
    await press(app, ".us-page", /^Add a machine$/);
    assert.ok(await until(async () => (await titleOf(app)) !== "iMessage"), "on to Places");
  } finally {
    await app.close();
  }
});
