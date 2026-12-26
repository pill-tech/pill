// Settings → Integrations on a real hub: a connection whose built-in has left the catalog (a sign-in made before the
// built-in was taken out). The record still keeps it, so the Connected tab lists it by its name, says so, and
// disconnects it from its row: `integration.disconnect` alone, which takes its profile and its access with it. One
// confirm serves every such row: what one disconnect came to is never said in another's.
//
//   CHROME=… node --test test/integrations-removed-row-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

const cmd = (hub, name, args) => {
  const o = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  assert.ok(o?.ok !== false && o?.result?.ok !== false, `${name}: ${J(o)}`);
  return o;
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const of = (hub, kind, id) => rows(hub, kind).filter((r) => r.integration_id === id);
const until = async (ok, what, ms = 15_000) => {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) if (await ok()) return;
  assert.fail(`never: ${what}`);
};

const ROW = `[...document.querySelectorAll('.um-int-conn tbody tr, .um-int-conn-rows > li')].find((r) => r.textContent.includes('Docusign'))`;
const BTN = `(${ROW})?.querySelector('button[aria-label="Disconnect Docusign"]')`;
const DIALOG = `document.querySelector('[role="alertdialog"]')`;
const inDialog = (word) => `[...${DIALOG}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(word)})`;

const machine = (hub, name) => {
  const n = rows(hub, "node").find((x) => x.name === name && !x.revoked);
  assert.ok(n, `the demo's ${name}`);
  return n;
};
/** Settings → Integrations on a page with the stand-in in it. */
const openPage = async (app) => {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
  await app.send("Page.reload", {});
  await sleep(300);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && Array.isArray(globalThis.__wbSent)", 30_000);
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations" } }), true)`);
};

for (const [view, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]])
  test(`a connection whose built-in left the catalog is listed and disconnected from its row (${view})`, { skip: why || false }, async (t) => {
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const node = machine(app.hub, "Studio server");
      const project = rows(app.hub, "project").find((p) => !p.archived);
      cmd(app.hub, "integration.connect", { integration_id: "github", default_node: node.id });
      cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work", capability_tier: "standard" });
      // As the app's own setup writes a hosted one: a default machine and no tier, and none on its profile.
      cmd(app.hub, "integration.connect", { integration_id: "docusign", default_node: node.id });
      cmd(app.hub, "integration.profile_add", { integration_id: "docusign", name: "Legal", capability_tier: "standard" });
      cmd(app.hub, "integration.set_access", { place: { kind: "project", project: project.id }, integration_id: "docusign", all_profiles: true, max_capability_tier: "standard" });
      signInSeeded(HUB, app.hub);
      const [kept] = of(app.hub, "integration_connection", "docusign");
      assert.ok(kept, "the record keeps it");

      await openPage(app);
      await app.until(`!!(${BTN})`, 15_000);

      // One row, its state in words, no way to a page it does not have, and the ones still shipped left as they were.
      const row = await app.run(`(() => { const r = ${ROW}; return { words: r.innerText, buttons: r.querySelectorAll('button').length, chev: !!r.querySelector('.ic.s'), fault: !!r.querySelector('.fault') }; })()`);
      assert.match(row.words, /Retired/);
      assert.doesNotMatch(row.words, /Studio server/, "the default machine is not said to hold its sign-in");
      assert.ok(await app.run(`!!(${ROW}).querySelector('.um-int-ic[data-kind="retired"] use[href="#i-retired"]')`), "the empty slot");
      assert.deepEqual([row.buttons, row.chev, row.fault], [1, false, false], J(row));
      assert.equal(await app.run(`[...document.querySelectorAll('.um-int-conn tbody tr, .um-int-conn-rows > li')].filter((r) => /Retired/.test(r.textContent)).length`), 1, "nothing else is called retired");
      assert.ok(await app.run(`!!document.querySelector('[data-detail-key="int:github"]')`), "GitHub still opens its page");
      // Its painted part: a finger's button reaches 44 by a clear border around the pill.
      assert.ok(await app.run(`parseFloat(getComputedStyle(${BTN}).borderTopLeftRadius) >= ${BTN}.clientHeight / 2`), "a pill");
      assert.ok(await app.run("document.scrollingElement.scrollWidth <= innerWidth"), "nothing scrolls sideways");

      // Asked first: what stops is named, and Cancel leaves it all, the focus back on the row's button.
      await app.run(`(${BTN}.focus(), ${BTN}.click(), true)`);
      await app.until(`!!${DIALOG}`, 10_000);
      const says = await app.run(`${DIALOG}.innerText`);
      assert.match(says, /Disconnect Docusign\?/);
      assert.match(says, /The Legal sign-in is removed\./);
      assert.ok(says.includes(project.name), `the project that loses it: ${says}`);
      await app.run(`(${inDialog("Cancel")}.click(), true)`);
      await app.until(`!${DIALOG} && document.activeElement === ${BTN}`, 10_000);
      assert.equal(of(app.hub, "integration_connection", "docusign").length, 1);

      // Then it goes, with its profile and its access.
      await app.run(`(${BTN}.click(), true)`);
      await app.until(`!!${DIALOG}`, 10_000);
      await app.run(`(${inDialog("Disconnect")}.click(), true)`);
      await until(() => !of(app.hub, "integration_connection", "docusign").length, "the record lets it go");
      assert.deepEqual([of(app.hub, "integration_profile", "docusign").length, of(app.hub, "integration_access", "docusign").length], [0, 0]);
      await app.until(`!${DIALOG} && !(${ROW})`, 10_000);
      const told = await app.run("document.body.innerText");
      assert.match(told, /Docusign disconnected/);
      assert.doesNotMatch(told, /may still be on/, "its machine is connected: nothing is left behind");
      await app.until(`document.activeElement?.matches('.um-int-tab[aria-selected="true"]')`, 10_000);
      assert.equal(of(app.hub, "integration_connection", "github").length, 1, "GitHub is untouched");

      // The one command, by the connection's id: a secret clear would be refused for an integration no catalog has.
      const sent = (await app.run("globalThis.__wbSent")).filter((s) => /disconnect|secret_clear|profile_remove/.test(s.name));
      assert.deepEqual(sent.map((s) => [s.name, s.args.connection]), [["integration.disconnect", kept.id]]);
    } finally {
      await app.close();
    }
  });

test("a refused or slow disconnect is told in its own confirm alone; one on an away machine may leave its sign-in; the search finds the row", { skip: why || false }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    cmd(app.hub, "integration.connect", { integration_id: "docusign", default_node: machine(app.hub, "Studio server").id });
    cmd(app.hub, "integration.profile_add", { integration_id: "docusign", name: "Legal", capability_tier: "standard" });
    const home = machine(app.hub, "Home server");
    cmd(app.hub, "integration.connect", { integration_id: "actual-budget", default_node: home.id });
    cmd(app.hub, "integration.profile_add", { integration_id: "actual-budget", name: "Finance", capability_tier: "standard", node: home.id });
    signInSeeded(HUB, app.hub);
    await openPage(app);

    const btn = (name) => `document.querySelector('button[aria-label="Disconnect ${name}"]')`;
    const kept = (id) => of(app.hub, "integration_connection", id).length;
    const ask = async (name) => {
      await app.until(`!${DIALOG} && !!${btn(name)}`, 15_000);
      await app.run(`(${btn(name)}.click(), true)`);
      await app.until(`${DIALOG}?.innerText.includes('Disconnect ${name}?')`, 10_000);
    };
    const press = (word) => app.run(`(${inDialog(word)}.click(), true)`);
    const cancel = async () => (await press("Cancel"), await app.until(`!${DIALOG}`, 10_000));
    /** The confirm asked now: its question, whether its Disconnect is out, and why it was refused. */
    const now = () => app.run(`(() => { const d = ${DIALOG}; return d && { asks: /Disconnect [^?]+\\?/.exec(d.innerText)?.[0], busy: ${inDialog("Disconnect")}.getAttribute('aria-disabled') === 'true', why: d.querySelector('[role="alert"]')?.innerText.trim() ?? "" }; })()`);
    const set = (fail, hold) => app.run(`(globalThis.__wbFail = ${J(fail ? { "integration.disconnect": fail } : {})}, globalThis.__wbHold = ${J(hold ? { "integration.disconnect": hold } : {})}, true)`);
    const release = async () => assert.equal(await app.run("globalThis.__wbRelease()"), 1, "Docusign's was still out");
    const sent = () => app.run(`globalThis.__wbSent.filter((s) => s.name === "integration.disconnect")`);
    const NO = "The sign-in is in use";

    // Refused: why is in the confirm, which stays, ready for another try; opened again, it says nothing of it.
    await set(NO, 0);
    await ask("Docusign");
    await press("Disconnect");
    await app.until(`!!${DIALOG}?.querySelector('[role="alert"]')`, 10_000);
    assert.deepEqual(await now(), { asks: "Disconnect Docusign?", busy: false, why: NO });
    assert.equal(kept("docusign"), 1);
    await cancel();
    await ask("Docusign");
    assert.deepEqual(await now(), { asks: "Disconnect Docusign?", busy: false, why: "" });

    // Docusign's is out and its confirm put away: Actual Budget's own is ready, and the refusal is not said there.
    await set(NO, true);
    await press("Disconnect");
    await app.until(`${inDialog("Disconnect")}?.getAttribute('aria-disabled') === 'true'`, 5_000);
    await cancel();
    await ask("Actual Budget");
    assert.deepEqual(await now(), { asks: "Disconnect Actual Budget?", busy: false, why: "" });
    await release();
    await app.until(`!!globalThis.__wbSent.filter((s) => s.name === "integration.disconnect").at(-1).refused`, 10_000);
    await sleep(300);
    assert.deepEqual(await now(), { asks: "Disconnect Actual Budget?", busy: false, why: "" });
    await cancel();
    await ask("Docusign");
    assert.deepEqual(await now(), { asks: "Disconnect Docusign?", busy: false, why: "" });

    // Out again, its confirm put away and opened again: still out, and there the refusal is said.
    await set(NO, true);
    await press("Disconnect");
    await app.until(`${inDialog("Disconnect")}?.getAttribute('aria-disabled') === 'true'`, 5_000);
    await cancel();
    await ask("Docusign");
    assert.deepEqual(await now(), { asks: "Disconnect Docusign?", busy: true, why: "" });
    await release();
    await app.until(`!!${DIALOG}?.querySelector('[role="alert"]')`, 10_000);
    assert.deepEqual(await now(), { asks: "Disconnect Docusign?", busy: false, why: NO });

    // One that succeeds behind Actual Budget's confirm leaves that one open.
    await set("", true);
    await press("Disconnect");
    await app.until(`${inDialog("Disconnect")}?.getAttribute('aria-disabled') === 'true'`, 5_000);
    await cancel();
    await ask("Actual Budget");
    assert.equal(kept("docusign"), 1, "Docusign's is still out");
    await release();
    await until(() => !kept("docusign"), "Docusign goes");
    await app.until(`document.body.innerText.includes("Docusign disconnected") && !${btn("Docusign")}`, 10_000);
    assert.deepEqual(await now(), { asks: "Disconnect Actual Budget?", busy: false, why: "" });
    await cancel();

    // The search finds it, by its name or its id, as the row with its Disconnect; its machine is its profile's own.
    await set("", 0);
    const type = (q) => app.run(`(() => { const i = document.querySelector('.um-int-top input'); i.value = ${J(q)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    for (const q of ["Actual Budget", "actual-b"]) {
      await type(q);
      await app.until(`/Actual Budget\\s+Retired/.test(document.querySelector('.um-int-found .us-rows')?.innerText ?? "") && !!document.querySelector('.um-int-found button[aria-label="Disconnect Actual Budget"]')`, 5_000);
    }
    await ask("Actual Budget");
    assert.match(await app.run(`${DIALOG}.innerText`), /The Finance sign-in is removed from Home server\./);
    await press("Disconnect");
    await until(() => !kept("actual-budget"), "Actual Budget goes");
    // Its machine is away: the hub's wipe did not reach it.
    await app.until(`document.body.innerText.includes("Actual Budget disconnected. A sign-in may still be on Home server, which is not connected.")`, 10_000);
    await app.until(`!${DIALOG} && document.activeElement?.matches('.um-int-top input')`, 10_000);
    assert.equal((await sent()).length, 5, "one command a press");
  } finally {
    await app.close();
  }
});
