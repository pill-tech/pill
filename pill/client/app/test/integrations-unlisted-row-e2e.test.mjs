// Settings → Integrations on a real hub: a connection made before its built-in was held back from the catalog. It still
// runs, so the Added tab lists it Unlisted, by its own name and icon, and disconnects it from its row; nothing
// offers it anywhere else, before or after. And each confirm, its own and a shipped built-in's, names the routines the
// integration's triggers set off, as the hub keeps them (`when: { kind: "integration_trigger" }`), those whose check
// calls it first (`gate.integration_poll`), and what becomes of them; so do a profile's Remove (those that watch it alone, never one that is off) and a custom plugin's.
//
//   CHROME=… node --test test/integrations-unlisted-row-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { CHECKED, HUB, PLUGIN, WOKEN, cmd, offerQuickBooks, rows, seedPlugin, seedUnlisted, triggerRoutine } from "./integrations-unlisted-seed.mjs";

const STAND_IN = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

const LIST = `[...document.querySelectorAll('.um-int-conn tbody tr, .um-int-conn-rows > li')]`;
const BTN = `document.querySelector('button[aria-label="Disconnect QuickBooks"]')`;
const ROW = `${BTN}?.closest('tr, li')`;
const DIALOG = `document.querySelector('[role="alertdialog"]')`;
const TOAST = `document.querySelector('.u-toast-item:not([data-leaving])')`;
const inDialog = (word) => `[...${DIALOG}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(word)})`;
/** The names under one kind of what stops, and how many it says there are. */
const stops = (kind) => `(() => { const r = [...${DIALOG}.querySelectorAll('.us-stops li')].find((x) => x.querySelector('.us-row-n').textContent === ${J(kind)}); return r && [r.querySelector('.us-row-s').textContent, r.querySelector('.us-row-v').textContent]; })()`;
const goTo = (path) => `(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path ? { path } : {}) })} }), true)`;
const type = (q) => `(() => { const i = document.querySelector('.um-int-top input'); i.value = ${J(q)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;

for (const [view, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]])
  test(`a held-back built-in connected before is Unlisted and disconnected from its row; confirms name the routines triggers set off (${view})`, { skip: why || false }, async (t) => {
    offerQuickBooks();
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const { project } = seedUnlisted(app.hub);
      const of = (kind, id) => rows(app.hub, kind).filter((r) => r.integration_id === id);
      await app.run(goTo());
      await app.until(`!!${BTN}`, 15_000);

      // One row, its state in words, its own icon, and no way to a page it does not have.
      const row = await app.run(`(() => { const r = ${ROW}; return { words: r.innerText, buttons: r.querySelectorAll('button').length, fault: !!r.querySelector('.fault'), icon: r.querySelector('.um-int-ic').dataset.kind ?? "", blank: !!r.querySelector('.um-int-ic rect[x="4"][rx="3"]') }; })()`);
      assert.match(row.words, /Unlisted/);
      assert.doesNotMatch(row.words, /Retired/);
      assert.deepEqual([row.buttons, row.fault, row.icon, row.blank], [1, false, "", false], J(row));
      if (view === "desktop") for (const w of [/Product/, /Studio server/]) assert.match(row.words, w);
      assert.equal(await app.run(`${LIST}.filter((r) => /Unlisted/.test(r.textContent)).length`), 1);
      assert.equal(await app.run(`${LIST}.filter((r) => /Docusign/.test(r.textContent) && /Retired/.test(r.textContent)).length`), 1, "a retired one is still that");
      assert.ok(await app.run("document.scrollingElement.scrollWidth <= innerWidth"), "nothing scrolls sideways");

      // Found by the search as that row, and by no other.
      await app.run(type("quickbooks"));
      await app.until(`/QuickBooks\\s+Unlisted/.test(document.querySelector('.um-int-found .us-rows')?.innerText ?? "")`, 5_000);
      assert.equal(await app.run(`[...document.querySelectorAll('.um-int-found .um-int-name')].filter((n) => n.textContent.trim() === 'QuickBooks').length`), 1);
      await app.run(type(""));

      // Its confirm: what goes and what stops, never that it left the catalog.
      await app.until(`!!${ROW}`, 5_000);
      await app.run(`(${BTN}.focus(), ${BTN}.click(), true)`);
      await app.until(`!!${DIALOG}`, 10_000);
      const says = await app.run(`${DIALOG}.innerText`);
      assert.match(says, /Disconnect QuickBooks\?/);
      assert.match(says, /The Product sign-in is removed from Studio server\./);
      assert.doesNotMatch(says, /retired|catalog|unlisted/i);
      assert.deepEqual(await app.run(stops("Routines")), [`Won't run: ${CHECKED.quickbooks}`, "1"], "it has no trigger; the check of one calls it");
      assert.deepEqual(await app.run(stops("Places")), [`Access removed: ${project.name}`, "1"]);
      await app.run(`(${inDialog("Cancel")}.click(), true)`);
      await app.until(`!${DIALOG} && document.activeElement === ${BTN}`, 10_000);
      assert.equal(of("integration_connection", "quickbooks").length, 1);

      // Then it goes, with its profile and its access, and nothing here offers it again.
      await app.run(`(${BTN}.click(), true)`);
      await app.until(`!!${DIALOG}`, 10_000);
      await app.run(`(${inDialog("Disconnect")}.click(), true)`);
      // The stand-in machine refuses to forget a sign-in: the toast says so, as from an integration's own page.
      await app.until(`!${DIALOG} && !(${ROW}) && /^QuickBooks disconnected Pill could not confirm its sign-in was removed from Studio server\\.$/.test(${TOAST}?.innerText.replace(/\\s+/g, ' ').trim() ?? '')`, 15_000);
      assert.ok(await app.run(`[...${TOAST}.querySelectorAll('.u-toast-t, .u-toast-s')].every((x) => x.scrollHeight <= x.clientHeight + 1)`), "read whole, its machine with it");
      assert.deepEqual(["integration_connection", "integration_profile", "integration_access"].map((k) => of(k, "quickbooks").length), [0, 0, 0]);
      await app.run(type("quickbooks"));
      await app.until(`document.querySelector('.um-int-top input').value === 'quickbooks' && !document.querySelector('.um-int-browse')`, 5_000);
      assert.equal(await app.run(`[...document.querySelectorAll('.um-int-found .um-int-name')].filter((n) => n.textContent.trim() === 'QuickBooks').length`), 0, "gone, it is not offered");
      await app.run(type(""));

      // A shipped built-in's own page: its confirm names its routines too.
      await app.run(goTo(["github"]));
      const leave = `[...document.querySelectorAll('.us-danger button')].find((b) => b.textContent.trim() === 'Disconnect GitHub')`;
      await app.until(`!!${leave}`, 15_000);
      await app.run(`(${leave}.click(), true)`);
      await app.until(`!!${DIALOG}`, 10_000);
      const [names, n] = await app.run(stops("Routines"));
      assert.match(names, /^Won't run: /);
      for (const w of [...WOKEN.github, CHECKED.github]) assert.ok(names.includes(w), names);
      assert.equal(n, "3");
      // Its page lists under What they wake those its triggers wake, and not the one that only calls it.
      // That list alone: the confirm, still open, stands in the page's column and names all three.
      const wakes = await app.run(`document.querySelector('section[aria-labelledby="int-wakes"]').innerText`);
      for (const w of WOKEN.github) assert.ok(wakes.includes(w), w);
      assert.ok(!wakes.includes(CHECKED.github), wakes);
    } finally {
      await app.close();
    }
  });

test("a profile's Remove names the routines that watch it alone, a routine that is off none, and a custom plugin's Remove its own", { skip: why || false }, async (t) => {
  offerQuickBooks();
  const app = await openApp({ width: 1440, height: 900, plugins: true, restartable: true, signal: t.signal });
  try {
    const { node, project } = seedUnlisted(app.hub);
    // GitHub's second profile, watched by its id; the first is watched by its slug, and once by a routine since turned off.
    cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Personal", slug: "personal", capability_tier: "read_only" });
    signInSeeded(HUB, app.hub);
    const personal = rows(app.hub, "integration_profile").find((p) => p.slug === "personal");
    triggerRoutine(app.hub, project, "Read my own reviews", "github", personal.id, "prs.review_requested");
    cmd(app.hub, "routine.turn_off", { routine: triggerRoutine(app.hub, project, "Turned off", "github", "work", "prs.merged") });
    await seedPlugin(app, node, project);
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);

    const ask = async (path, label, title) => {
      const press = `[...document.querySelectorAll('.us-danger button')].find((b) => b.textContent.trim() === ${J(label)})`;
      await app.run(goTo(path));
      // Every profile's button says the same: its own page first.
      if (title) await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(title)}`, 15_000);
      await app.until(`!!${press} && !${press}.disabled`, 15_000);
      await app.run(`(${press}.click(), true)`);
      await app.until(`!!${DIALOG}?.querySelector('.us-stops')`, 10_000);
      return { places: await app.run(stops("Places")), routines: await app.run(stops("Routines")) };
    };
    const cancel = async () => {
      await app.run(`(${inDialog("Cancel")}.click(), true)`);
      await app.until(`!${DIALOG}`, 10_000);
    };

    // One of two: a place given every profile keeps the other, so only its routines are said to stop.
    const work = await ask(["github", "work"], "Remove profile", "Work");
    assert.deepEqual(work.places, [project.name, "1"]);
    assert.deepEqual([work.routines[1], [...WOKEN.github, CHECKED.github].every((w) => work.routines[0].includes(w))], ["3", true], work.routines[0]);
    assert.doesNotMatch(work.routines[0], /Read my own reviews|Turned off/);
    await cancel();
    assert.deepEqual((await ask(["github", "personal"], "Remove profile", "Personal")).routines, ["Won't run: Read my own reviews", "1"]);
    await cancel();
    // The whole integration: every live one, still not the one that is off.
    const all = await ask(["github"], "Disconnect GitHub");
    assert.equal(all.routines[1], "4");
    assert.doesNotMatch(all.routines[0], /Turned off/);
    await cancel();
    assert.doesNotMatch(await app.run(`document.querySelector('.us-col').innerText`), /Turned off/, "nor under What they wake");

    // The owner's own plugin, on the real hub: named, then gone with its connection.
    const own = await ask(["plugins", PLUGIN.id], `Remove ${PLUGIN.name}`);
    assert.deepEqual(own, { places: [`Access removed: ${project.name}`, "1"], routines: [`Won't run: ${PLUGIN.routine}`, "1"] });
    await app.run(`(${inDialog("Remove")}.click(), true)`);
    await app.until(`!${DIALOG} && document.body.innerText.includes(${J(`${PLUGIN.name} removed`)})`, 15_000);
    assert.equal(rows(app.hub, "integration_connection").filter((k) => k.integration_id === PLUGIN.id).length, 0);
  } finally {
    await app.close();
  }
});
