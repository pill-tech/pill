// "Use existing sign-in on Studio" (waves/integrations #63974), driven as a member drives it on a real hub and a real
// `pill-node` whose person is signed in to GitHub's CLI (integrations-local-adopt-node.mjs). Pinned:
//
// - Opening the sheet looks and copies nothing: no profile, no file. The panel says where, whose and how it is kept, over
//   the usual way in.
// - The press imports, verifies on the machine with the copy, and only then says Connected; the token is in no command,
//   answer or word on the page.
// - A sign-in revoked leaves nothing behind it: no profile, no copy; why is said plainly and the usual way is there.
// - Canceled while it is verified, a new profile is gone and one signed in again keeps its own sign-in and account.
// - A machine that cannot, or a hub that does not offer it, is asked nothing, and the sheet is as it always was.
//
//   CHROME=… node --test test/integrations-local-adopt-e2e.test.mjs    (needs release pill-hub, pill-node and stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { SPY, cmd, missing, rows, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { FEATURE, FEATURE_OFF, GH_TOKEN, GH_TOKEN_2, signInAs, signedInNode } from "./integrations-local-adopt-node.mjs";

const J = JSON.stringify;
const why = missing();
const DETECT = "integration.local_signin_detect";
const ADOPT = "integration.profile_local_signin_adopt";
const CANCEL = "integration.profile_local_signin_cancel";
const PANEL = `(document.querySelector('.um-int-adopt')?.innerText ?? '')`;
const sheetText = (app) => app.run(`document.querySelector('.u-sheet')?.innerText ?? ''`);
const sent = async (app, name) => (await app.run("globalThis.__osSent ?? []")).filter((s) => !name || s.name === name);
const profiles = (app) => rows(app.hub, "integration_profile").filter((p) => p.integration_id === "github");
/** The foot does nothing for 500ms after the press that began it, as the other half of a double press: a member's comes later. */
const press = async (app, scope, words) => {
  if (scope === ".u-sheet-f") await sleep(600);
  return app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.getClientRects().length && !b.disabled && b.textContent.trim() === ${J(words)}); if (!b) return false; b.click(); return true; })()`);
};
/** What the node keeps for GitHub's profiles: every file's path. */
const kept = (live) => {
  const at = join(live.data, "integrations", "profiles", "github");
  return existsSync(at) ? readdirSync(at, { recursive: true }).map(String).filter((f) => f.endsWith("hosts.yml")) : [];
};

/** What its adoptions keep of their own while one is under way. */
const underWay = (live) => {
  const at = join(live.data, "integrations", "secrets", ".adopting");
  return existsSync(at) ? readdirSync(at) : [];
};
const until = async (what, holds, ms = 20_000) => {
  for (const end = Date.now() + ms; !holds(); await sleep(100)) assert.ok(Date.now() < end, what);
};

async function open(app, node, integration = "github", more = {}) {
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await app.run(`__pill.integrations.openSetup(${J({ integration, node, ...more })})`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-setup')`, 15_000);
}
const close = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000);
  await sleep(300);
};
const spied = async (app) => {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SPY });
  await app.send("Page.reload", {});
  await sleep(300);
};

test("found, used by the press alone, verified on the machine, and rolled back where it is revoked", { skip: why || false }, async (t) => {
  const app = await withHubEnv(FEATURE, () => openApp({ width: 1440, height: 900, plugins: true, signal: t.signal }));
  let live;
  try {
    live = await signedInNode(app);
    await spied(app);

    // Looked for, and nothing copied.
    await open(app, live.id);
    await app.until(`${PANEL}.includes('octocat-e2e')`, 15_000);
    const panel = await app.run(PANEL);
    for (const w of ["Found on", "Live studio", "Source", "GitHub CLI", "Account", "Stored", "Isolated on Live studio", "Use existing sign-in on Live studio"]) assert.ok(panel.includes(w), `${w}: ${panel}`);
    assert.ok(await app.run(`[...document.querySelectorAll('.u-sheet-f button')].some((b) => /^Get a code$/.test(b.textContent.trim()) && !b.disabled)`), "the usual way in is there");
    await sleep(500);
    assert.deepEqual([(await sent(app, ADOPT)).length, profiles(app).length, kept(live).length], [0, 0, 0], "opening it copies nothing");
    assert.deepEqual(Object.keys((await sent(app, DETECT))[0].args).sort(), ["integration_id", "node_id"]);

    // Another machine, one from before: let go at once, and it is asked nothing.
    const other = await app.run(`(() => { const s = document.querySelector('.um-int-setup-on select'); const o = [...s.options].find((o) => o.value !== ${J(live.id)} && !o.disabled); s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); return o.value; })()`);
    await app.until(`!document.querySelector('.um-int-adopt')`, 5000);
    await sleep(500);
    assert.ok(!(await sent(app, DETECT)).some((s) => s.args.node_id === other), "a machine that cannot is asked nothing");
    await app.run(`(() => { const s = document.querySelector('.um-int-setup-on select'); s.value = ${J(live.id)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`${PANEL}.includes('octocat-e2e')`, 15_000);

    // Revoked: why, nothing left behind, and the usual way in.
    writeFileSync(join(live.dir, "revoked"), "");
    assert.ok(await press(app, ".um-int-adopt", "Use existing sign-in on Live studio"));
    await app.until(`(document.querySelector('.um-int-adopt .u-note.fault')?.innerText ?? '').includes('expired or was revoked')`, 30_000);
    const said = await sheetText(app);
    assert.ok(!said.includes("Connected") && !said.includes(live.data) && !said.includes("HTTP 401"), said);
    assert.ok(await app.run(`[...document.querySelectorAll('.u-sheet-f button')].some((b) => /^Get a code$/.test(b.textContent.trim()) && !b.disabled)`), "one press away");
    for (let i = 0; i < 50 && profiles(app).length; i++) await sleep(100);
    assert.deepEqual([profiles(app).length, kept(live).length], [0, 0], "nothing left behind");
    rmSync(join(live.dir, "revoked"));

    // Good: verifying while the machine checks, connected only after.
    writeFileSync(join(live.dir, "hold"), "");
    assert.ok(await press(app, ".um-int-adopt", "Check again"));
    await app.until(`${PANEL}.includes('Verifying with GitHub')`, 20_000);
    assert.ok(!(await sheetText(app)).includes("Connected"));
    assert.ok(profiles(app).every((p) => p.auth_state !== "ok"), "not said good while it is checked");
    rmSync(join(live.dir, "hold"));
    await app.until(`(document.querySelector('.u-sheet')?.innerText ?? '').includes('octocat-e2e') && !document.querySelector('.um-int-adopt')`, 30_000);
    assert.match(await sheetText(app), /Connected/);
    const [made] = profiles(app);
    assert.deepEqual([made.auth_state, made.account_label], ["ok", "octocat-e2e"]);
    const [file, ...more] = kept(live);
    assert.deepEqual(more, []);
    const at = join(live.data, "integrations", "profiles", "github", file);
    assert.ok(readFileSync(at, "utf8").includes(GH_TOKEN) && (statSync(at).mode & 0o777) === 0o600);
    assert.ok(readFileSync(join(live.home, ".config/gh/hosts.yml"), "utf8").includes(GH_TOKEN), "the person's own is as it was");
    // The secret is nowhere but on the machine.
    assert.ok(!J(await sent(app)).includes(GH_TOKEN));
    assert.ok(!(await app.run("document.documentElement.outerHTML")).includes(GH_TOKEN));
    assert.ok(!J(rows(app.hub, "integration_profile")).includes(GH_TOKEN));
    assert.ok(!live.log().includes(GH_TOKEN), "nor in the node's log");
    await press(app, ".u-sheet-f", "Done");

    // AWS, from its list of ways in: a revoked key leaves the list as it was; a good one, its ID sealed on the machine,
    // ends on the last step as any other sign-in does, and its check runs with it again after.
    await app.until(`!document.querySelector('.u-sheet')`, 5000);
    const aws = () => rows(app.hub, "integration_profile").filter((p) => p.integration_id === "aws");
    const listed = `[...document.querySelectorAll('.u-sheet button')].some((b) => b.getClientRects().length && b.textContent.includes('IAM Identity Center'))`;
    await open(app, live.id, "aws");
    await app.until(`${PANEL}.includes('AWS CLI') && ${listed}`, 15_000);
    writeFileSync(join(live.dir, "revoked"), "");
    assert.ok(await press(app, ".um-int-adopt", "Use existing sign-in on Live studio"));
    await app.until(`${PANEL}.includes('expired or was revoked') && ${listed}`, 30_000);
    for (let i = 0; i < 50 && aws().length; i++) await sleep(100);
    assert.equal(aws().length, 0);
    rmSync(join(live.dir, "revoked"));
    assert.ok(await press(app, ".um-int-adopt", "Check again"));
    await app.until(`[...document.querySelectorAll('.u-sheet-f button')].some((b) => b.textContent.trim() === 'Done')`, 30_000);
    const last = await sheetText(app);
    assert.ok(last.includes("Connected") && last.includes("Profile name") && !last.includes("IAM Identity Center"), last);
    assert.equal(aws()[0].auth_state, "ok");
    const tested = cmd(app.hub, "integration.profile_test", { integration_id: "aws", profile_id: aws()[0].id });
    assert.ok(J(tested).includes('"ok":true') && !J(tested).includes('"ok":false'), J(tested));
  } finally {
    await live?.stop();
    await app.close();
  }
});

test("canceled while it is verified, a new profile is gone and one signed in again keeps what it had", { skip: why || false }, async (t) => {
  const app = await withHubEnv(FEATURE, () => openApp({ width: 1440, height: 900, plugins: true, signal: t.signal }));
  let live;
  try {
    live = await signedInNode(app);
    await spied(app);
    const mark = (name) => join(live.dir, name);
    /** Presses `words`, waits until the machine's check runs, then cancels; the check ends well only after. */
    const canceled = async (words) => {
      rmSync(mark("checking"), { force: true });
      writeFileSync(mark("hold"), "");
      // Then the other half of a double press, on Cancel, which does not take it: in one script, so no busy machine parts them.
      const both = await app.run(`(async () => {
        const b = (scope, words) => [...document.querySelectorAll(scope + ' button')].find((b) => b.getClientRects().length && !b.disabled && b.textContent.trim() === words);
        const first = performance.now();
        b('.um-int-adopt', ${J(words)}).click();
        await new Promise((r) => setTimeout(r, 50));
        const cancel = b('.u-sheet-f', 'Cancel'), ms = performance.now() - first;
        cancel?.click();
        return { cancel: !!cancel, ms };
      })()`);
      assert.ok(both.cancel && both.ms < 500, J(both));
      await app.until(`${PANEL}.includes('Verifying with GitHub')`, 20_000);
      await until("the machine's check runs", () => existsSync(mark("checking")));
      assert.ok(await press(app, ".u-sheet-f", "Cancel"));
      await app.until(`!document.querySelector('.u-sheet')`, 5000);
      for (let i = 0; i < 50 && !(await sent(app, CANCEL)).length; i++) await sleep(100);
      const [adopt, cancel] = [(await sent(app, ADOPT)).at(-1).args, (await sent(app, CANCEL)).at(-1).args];
      assert.deepEqual(cancel, adopt, "of that very press");
      assert.match(cancel.attempt, /^[0-9a-f]{32}$/);
      await sleep(500);
      rmSync(mark("hold"));
      await until("the copy is gone", () => !underWay(live).length);
      await sleep(500);
    };

    // A new profile: nothing of it is left, here or on the machine.
    await open(app, live.id);
    await app.until(`${PANEL}.includes('octocat-e2e')`, 15_000);
    await canceled("Use existing sign-in on Live studio");
    await until("the profile is taken back", () => !profiles(app).length);
    assert.deepEqual(kept(live), []);

    // Not canceled: every step was on the machine the press named.
    await open(app, live.id);
    await app.until(`${PANEL}.includes('octocat-e2e')`, 15_000);
    assert.ok(await press(app, ".um-int-adopt", "Use existing sign-in on Live studio"));
    await app.until(`[...document.querySelectorAll('.u-sheet-f button')].some((b) => b.textContent.trim() === 'Done')`, 30_000);
    await press(app, ".u-sheet-f", "Done");
    await app.until(`!document.querySelector('.u-sheet')`, 5000);
    for (const { name, args } of await sent(app)) for (const key of ["node_id", "default_node", "node"]) if (args?.[key]) assert.equal(args[key], live.id, name);
    const [made] = profiles(app);
    assert.deepEqual([made.auth_state, made.account_label], ["ok", "octocat-e2e"]);
    const file = () => readFileSync(join(live.data, "integrations", "profiles", "github", kept(live)[0]), "utf8");

    // The person signs in to the CLI as someone else; signing the profile in again with that is canceled.
    signInAs(live, "octo-second", GH_TOKEN_2);
    await open(app, live.id, "github", { again: made.id });
    await app.until(`${PANEL}.includes('octo-second')`, 15_000);
    await canceled("Use existing sign-in on Live studio");
    const [after] = profiles(app);
    assert.deepEqual([after.id, after.auth_state, after.account_label], [made.id, "ok", "octocat-e2e"]);
    assert.ok(file().includes(GH_TOKEN) && !file().includes(GH_TOKEN_2), "the sign-in it had");

    // Let through, it is the other account's at once, by the hub's word and none of the sheet's.
    await open(app, live.id, "github", { again: made.id });
    await app.until(`${PANEL}.includes('octo-second')`, 15_000);
    assert.ok(await press(app, ".um-int-adopt", "Use existing sign-in on Live studio"));
    await app.until(`!document.querySelector('.u-sheet')`, 30_000);
    const [now] = profiles(app);
    assert.deepEqual([now.id, now.auth_state, now.account_label], [made.id, "ok", "octo-second"]);
    assert.ok(file().includes(GH_TOKEN_2));
    assert.ok(!(await sent(app, "integration.profile_update")).some((s) => "account_label" in s.args));
  } finally {
    await live?.stop();
    await app.close();
  }
});

test("a hub that does not offer it asks no machine, and its sheet is as it was", { skip: why || false }, async (t) => {
  const app = await withHubEnv(FEATURE_OFF, () => openApp({ width: 1440, height: 900, plugins: true, signal: t.signal }));
  let live;
  try {
    live = await signedInNode(app);
    await spied(app);
    await open(app, live.id);
    await sleep(1500);
    assert.deepEqual(await sent(app, DETECT), []);
    assert.equal(await app.run(`!!document.querySelector('.um-int-adopt')`), false);
    assert.ok(!(await sheetText(app)).includes("existing sign-in"));
    await close(app);
  } finally {
    await live?.stop();
    await app.close();
  }
});
