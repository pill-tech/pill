// Contact wikis on a real hub (S2; board waves/active #8532, #15797): the demo's contacts given wikis and groups
// (`demo/seed.mjs` `contactWikis`), then, in a headless Chrome (`CHROME`): your page's Wiki row and its count, your
// wiki opened from it with none of a project's chrome (no Hive Review, no Playbooks, `rules` a doc like any other),
// a doc, its links within the contact's wiki, a new doc saved to the contact's wiki, Move to, and Back to your page; a
// Trusted contact's Wiki row, the Contact wiki row of Access and what Remove deletes; a Trusted and a Read-only group's
// Member wikis; and a project's wiki unchanged beside it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { contactWikis } from "../demo/seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const hubCmd = (hub) => (name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const hubRows = (hub) => (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** The visible words of what matches, its hidden parts left out. */
const TEXT = (sel) => `[...document.querySelectorAll(${J(sel)})].map((e) => e.textContent.trim().replace(/\\s+/g, ' '))`;

test("contact wikis: your wiki, a contact's, a group's people's, and a project's beside them", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const cmd = hubCmd(app.hub);
    const rows = hubRows(app.hub);
    const ids = contactWikis({ cmd: (n, a) => cmd(n, a), rows });
    assert.ok(ids?.owner && ids.trusted && ids.readOnly && ids.trustedGroup && ids.readOnlyGroup, J(ids));
    const go = (place) => app.run(`__pill.go(${J(place)})`);
    // A press lands on the element as drawn then: a redraw between finding it and pressing it (rows arriving from the
    // hub's pages on a working set, Wave S3b) presses it again once drawn, never a stale node.
    const clickWhenDrawn = (sel) => app.until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.click(); return true; })()`, 20_000);

    /** From a doc up its trail, a crumb at a time, to its wiki: the page the wiki came from is named there (deeper, under "…"). */
    const upToWiki = async () => {
      const root = `#/assistant/wiki/${ids.owner}`;
      for (let i = 0; i < 4 && (await app.run(`location.hash`)) !== root; i++) {
        const was = await app.run(`location.hash`);
        await clickWhenDrawn('.wk nav.u-cr .u-cr-it[data-parent]>.u-cr-a');
        await app.until(`location.hash !== ${J(was)}`, 10_000);
      }
      assert.equal(await app.run(`location.hash`), root, "up to the wiki");
      await app.until(`!!document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')`, 10_000);
    };

    // Your page: the Wiki row under Channels, with the count of your docs.
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: "you-0" } });
    await app.until(`!!document.querySelector('.ads[data-sec=wiki] .awiki')`, 20_000);
    await app.until(`document.querySelector('.ads[data-sec=wiki] .awiki .al2')?.textContent === '4 docs'`, 20_000);
    assert.equal(await app.run(`document.querySelector('.ads[data-sec=wiki] .anm').textContent`), "Your wiki");
    assert.equal(await app.run(`document.querySelector('.ads[data-sec=wiki] .ago').textContent.trim()`), "Open wiki");
    assert.ok(await app.run(`document.querySelector('.ads[data-sec=chats]').compareDocumentPosition(document.querySelector('.ads[data-sec=wiki]')) & Node.DOCUMENT_POSITION_FOLLOWING`), "under Channels");

    // Opened: your wiki, full-bleed, the Assistant still the sidebar's place.
    await clickWhenDrawn('.ads[data-sec=wiki] .awiki');
    await app.until(`location.hash === ${J(`#/assistant/wiki/${ids.owner}`)} && !!document.querySelector('.wk .wk-bar')`, 20_000);
    await app.until(`document.querySelectorAll('.wk .wk-nav .wk-sec').length === 3 && document.querySelectorAll('.wk .wk-nav .wk-row').length >= 1`, 20_000);
    assert.equal(await app.run(`document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')?.textContent.trim()`), "You");
    assert.equal(await app.run(`!!document.querySelector('.wk .wk-hive, .wkr')`), false, "no Hive Review");
    assert.deepEqual(await app.run(TEXT(".wk .wk-nav .wk-sh")), ["People", "Preferences", "Routines"], "no Playbooks");
    // A contact's sub-wikis fold from their headings as a project's do, and start closed beside its top-level doc.
    const chevs = `[...document.querySelectorAll('.wk .wk-nav .wk-sec > .wk-shr > button.wk-nc')]`;
    assert.deepEqual(await app.run(`${chevs}.map((b) => [b.getAttribute('aria-label'), b.getAttribute('aria-expanded')])`), [["Open People", "false"], ["Open Preferences", "false"], ["Open Routines", "false"]]);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-nav .wk-sec .wk-row').length`), 0, "nothing under a closed section");
    await app.run(`${chevs}[0].click()`);
    await app.until(`${chevs}[0].getAttribute('aria-expanded') === 'true' && ${TEXT(".wk .wk-nav .wk-sec[data-open] .wk-row .wk-rn")}.join() === 'Family'`);
    assert.equal(await app.run(`location.hash`), `#/assistant/wiki/${ids.owner}`, "opened in place");
    await app.run(`${chevs}[0].click()`);
    await app.until(`${chevs}[0].getAttribute('aria-expanded') === 'false' && !document.querySelector('.wk .wk-nav .wk-sec .wk-row')`);
    assert.equal(await app.run(`!!document.querySelector('.wk .wk-row[data-fixed]')`), false, "rules is a doc like any other");
    assert.ok((await app.run(TEXT(".wk .wk-nav .wk-top .wk-rn"))).includes("Rules"));
    assert.match(await app.run(`[...document.querySelectorAll('[aria-current]')].map((e) => e.textContent.trim()).join('|')`), /Assistant/);

    // A doc: its link to another doc stays in your wiki.
    await go({ project: null, screen: { kind: "wiki", contact: ids.owner, slug: "preferences/food" } });
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Food'`, 20_000);
    await app.until(`!!document.querySelector('.wk .wk-md a.wk-lnk')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.wk .wk-md a.wk-lnk').getAttribute('href')`), `#/assistant/wiki/${ids.owner}/routines%2Fmornings`);
    await clickWhenDrawn('.wk .wk-md a.wk-lnk');
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Mornings' && location.hash === ${J(`#/assistant/wiki/${ids.owner}/routines%2Fmornings`)}`, 20_000);
    // Referenced by: Food, in your wiki.
    await app.until(`[...document.querySelectorAll('.wk .wk-blr')].some((a) => a.getAttribute('href') === ${J(`#/assistant/wiki/${ids.owner}/preferences%2Ffood`)})`, 20_000);

    // A new doc, saved to your wiki.
    await clickWhenDrawn('.wk .wk-bar .wk-new');
    await app.until(`!!document.querySelector('.wk .wk-ed input[name=title]')`, 10_000);
    const type = async (sel, text) => {
      await app.run(`document.querySelector(${J(sel)}).focus()`);
      await app.send("Input.insertText", { text });
    };
    await type(".wk .wk-ed input[name=title]", "Gifts");
    await type(".wk .wk-ed input[name=summary]", "What to give whom");
    await clickWhenDrawn('.wk .wk-ed .wk-save');
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Gifts'`, 20_000);
    const made = rows("wiki_page").find((p) => p.slug === "gifts");
    assert.equal(made?.contact, ids.owner, J(made));
    assert.equal(made?.project, undefined, "never a project's");

    // Move to: the sheet opens on your wiki's places.
    await clickWhenDrawn('.wk .wk-bar .wk-more');
    await app.until(`document.querySelectorAll('.u-menu .u-menu-i').length > 0`, 10_000);
    const items = await app.run(`[...document.querySelectorAll('.u-menu .u-menu-i')].map((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim())`);
    assert.ok(items.includes("Move to") && items.includes("Pin to top of Wiki"), J(items));
    // A contact's wiki doc is never pinned to a sidebar.
    assert.ok(!items.includes("Pin to sidebar") && !items.includes("Unpin from sidebar"), J(items));
    await app.run(`[...document.querySelectorAll('.u-menu .u-menu-i')].find((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim() === 'Move to').click()`);
    await app.until(`!!document.querySelector('.wkm input[name=name]')`, 10_000);
    const places = await app.run(`[...document.querySelectorAll('.wkm .wkm-pl')].map((p) => p.textContent.trim())`);
    assert.ok(places.some((p) => p.startsWith("Preferences")) && !places.some((p) => p.startsWith("Playbooks")), J(places));
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.wkm input[name=name]')`, 10_000);

    // Up its trail: the wiki, then your page.
    await upToWiki();
    await clickWhenDrawn('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a');
    await app.until(`location.hash === '#/assistant/approved/you-0'`, 10_000);
    await app.until(`document.querySelector('.ads[data-sec=wiki] .awiki .al2')?.textContent === '5 docs'`, 20_000);

    // In a narrow pane the list is behind "Docs" and the wiki's first doc is open at its own address: the trail stands in
    // the bar, whole and clear of "Docs", and leads up all the same.
    const size = (width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
    await size(640, 900);
    await go({ project: null, screen: { kind: "wiki", contact: ids.owner } });
    await app.until(`!!document.querySelector('.wk.wk-narrow .wk-bar .wk-pages') && !!document.querySelector('.wk .wk-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a')`, 20_000);
    const bar = await app.run(`(() => { const r = (s) => document.querySelector(s).getBoundingClientRect(); const up = r('.wk .wk-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a'), docs = r('.wk .wk-bar .wk-pages'), l = document.querySelector('.wk .wk-bar nav.u-cr .u-cr-it[data-parent] .u-cr-l'); return { up: document.querySelector('.wk .wk-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a').textContent.trim(), gap: Math.round(docs.left - up.right), cut: l.scrollWidth > l.clientWidth, trails: [...document.querySelectorAll('.wk nav.u-cr')].filter((e) => e.getClientRects().length).length }; })()`);
    assert.deepEqual({ ...bar, gap: bar.gap >= 0 }, { up: "You", gap: true, cut: false, trails: 1 }, J(bar));
    await clickWhenDrawn('.wk .wk-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a');
    await app.until(`location.hash === '#/assistant/approved/you-0'`, 10_000);
    await size(1440, 900);

    // A Trusted contact: their Wiki row, Contact wiki in the comparison, and what Remove deletes.
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ids.trusted } });
    await app.until(`document.querySelector('.ads[data-sec=wiki] .awiki .al2')?.textContent === '2 docs'`, 20_000);
    assert.equal(await app.run(`document.querySelector('.ads[data-sec=wiki] .anm').textContent`), "Wiki");
    await app.until(`!!document.querySelector('[data-sec=access] table.acmt')`, 20_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('[data-sec=access] table.acmt tbody tr')].find((r) => r.querySelector('th').textContent === 'Contact wiki') && [...[...document.querySelectorAll('[data-sec=access] table.acmt tbody tr')].find((r) => r.querySelector('th').textContent === 'Contact wiki').querySelectorAll('td')].map((d) => d.textContent.trim())`), ["Own wiki", "Trusted wikis, edit own"]);
    await clickWhenDrawn('button[aria-label="Remove Noor"]');
    await app.until(`!!document.querySelector('.arm .arw')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.arm .arw').textContent.trim()`), "Removes Noor and permanently deletes their 2 wiki docs.");
    await app.run(`[...document.querySelectorAll('.arm button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
    // Their wiki: its trail says their name.
    await clickWhenDrawn('.ads[data-sec=wiki] .awiki');
    await app.until(`location.hash === ${J(`#/assistant/wiki/${ids.trusted}`)} && document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')?.textContent.trim() === 'Noor'`, 20_000);

    // A Trusted group: no wiki of its own; its people's wikis, read and written, but a Read-only person's (Jordan's):
    // walled off from other contacts (AHM-S1), as the hub reads it.
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ids.trustedGroup } });
    await app.until(`!!document.querySelector('[data-sec=member-wikis]')`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.ads[data-sec=wiki]')`), false, "no group wiki");
    assert.equal(await app.run(`document.querySelector('[data-sec=member-wikis] > p.aq').textContent`), "Uses members’ wikis (read & write).");
    await app.until(`document.querySelectorAll('[data-sec=member-wikis] .awiki').length === 2`, 20_000);
    assert.deepEqual(await app.run(TEXT("[data-sec=member-wikis] .awiki .anm")), ["Your wiki", "Noor’s wiki"]);
    await clickWhenDrawn('button[aria-label="Remove Lisbon trip"]');
    await app.until(`!!document.querySelector('.arm .arw')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.arm .arw').textContent.trim()`), "Removes Lisbon trip from your assistant.");
    await app.run(`[...document.querySelectorAll('.arm button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
    await app.run(`[...document.querySelectorAll('[data-sec=member-wikis] .awiki')].find((a) => a.dataset.id === ${J(ids.trusted)}).click()`);
    await app.until(`location.hash === ${J(`#/assistant/wiki/${ids.trusted}`)}`, 10_000);

    // A Read-only group: its Read-only people's wikis alone, read only.
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ids.readOnlyGroup } });
    await app.until(`document.querySelectorAll('[data-sec=member-wikis] .awiki').length === 1`, 20_000);
    assert.equal(await app.run(`document.querySelector('[data-sec=member-wikis] > p.aq').textContent`), "Uses read-only members’ wikis (read-only).");
    assert.deepEqual(await app.run(TEXT("[data-sec=member-wikis] .awiki .anm")), ["Jordan Lee’s wiki"]);

    // Back from a doc deep in your wiki, opened from your second channel's page (`you-1`): to that page, never `you-0`
    // (Review 2, n2). A reload keeps it (the tab's Back stack, #45371), on a doc opened straight from that page or through
    // the wiki (#54888 M1); opened by its address in a new tab, Back goes to your own page.
    const openPreferences = async () => {
      const chev = '.wk .wk-nav .wk-sec:has(> .wk-shr a.wk-shl[href$="preferences%2F"]) > .wk-shr > button.wk-nc';
      // Open already where the tab opened it before: kept on the device.
      await app.until(`(() => { const b = document.querySelector(${J(chev)}); if (b?.getAttribute('aria-expanded') === 'false') b.click(); return b?.getAttribute('aria-expanded') === 'true'; })()`, 20_000);
    };
    /** From a doc straight to your page by its trail, drawn in the row or listed under "…"; the address it lands on. */
    const upToYou = async () => {
      const link = '.wk nav.u-cr .u-cr-it>a.u-cr-a[href^="#/assistant/approved/"]';
      const row = `[...document.querySelectorAll('.u-cr-menu [role=menuitem]')].find((e) => e.textContent.trim() === 'You')`;
      // The owner's row read: until then the trail names no "You".
      await app.until(`document.querySelector(${J(link)})?.textContent.trim() === 'You' || !!${row} || (document.querySelector('.u-cr-menu') || document.querySelector('.wk nav.u-cr .u-cr-more')?.click(), false)`, 20_000);
      await app.run(`(document.querySelector(${J(link)}) ?? ${row}).click()`);
      await app.until(`location.hash.startsWith('#/assistant/approved/')`, 10_000);
      return app.run(`location.hash`);
    };
    cmd("assistant.contact.add_owner_line", { line: "iMessage", handle: "+1 415 555 0101" });
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: "you-1" } });
    await app.until(`!!document.querySelector('.ads[data-sec=wiki] .awiki')`, 20_000);
    await clickWhenDrawn('.ads[data-sec=wiki] .awiki');
    await app.until(`location.hash === ${J(`#/assistant/wiki/${ids.owner}`)} && document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')?.getAttribute('href') === '#/assistant/approved/you-1'`, 20_000);
    // Preferences starts closed beside the top-level doc: its chevron opens it, then its row opens the doc.
    await openPreferences();
    await clickWhenDrawn('.wk .wk-nav a.wk-row[href$="preferences%2Ffood"]');
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Food'`, 20_000);
    await clickWhenDrawn('.wk .wk-md a.wk-lnk');
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Mornings'`, 20_000);
    await upToWiki();
    assert.equal(await app.run(`document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a').getAttribute('href')`), "#/assistant/approved/you-1", "its trail still names the page it came from");
    await clickWhenDrawn('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a');
    await app.until(`location.hash === '#/assistant/approved/you-1'`, 10_000);
    await go({ project: null, screen: { kind: "wiki", contact: ids.owner, slug: "preferences/food" } });
    // Loaded again, and the owner's row read: until then the trail names no "You".
    const foodAgain = () => app.until(`typeof __pill !== 'undefined' && !window.__before && document.getElementById('wk-dt')?.textContent === 'Food' && !!document.querySelector('.wk nav.u-cr .u-cr-it[data-parent]>.u-cr-a')`, 30_000).then(upToWiki).then(() => app.until(`document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')?.textContent.trim() === 'You'`, 20_000));
    await app.run(`(window.__before = true)`);
    await app.send("Page.reload", {});
    await foodAgain();
    assert.equal(await app.run(`document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a').getAttribute('href')`), "#/assistant/approved/you-1", "reloaded: still the page it came from");
    await clickWhenDrawn('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a');
    await app.until(`location.hash === '#/assistant/approved/you-1'`, 10_000);
    // Reloaded on a doc opened through the wiki, as a member opens one: the entry behind it is the wiki, and the page is
    // the one behind that. Gone up to from the doc itself, never by way of the wiki, whose entry has the page right behind.
    await clickWhenDrawn('.ads[data-sec=wiki] .awiki');
    await app.until(`location.hash === ${J(`#/assistant/wiki/${ids.owner}`)} && !!document.querySelector('.wk .wk-nav .wk-sec')`, 20_000);
    await openPreferences();
    await clickWhenDrawn('.wk .wk-nav a.wk-row[href$="preferences%2Ffood"]');
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Food'`, 20_000);
    await app.run(`(window.__before = true)`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !window.__before && document.getElementById('wk-dt')?.textContent === 'Food'`, 30_000);
    assert.equal(await upToYou(), "#/assistant/approved/you-1", "reloaded on a doc opened through the wiki: still the page it came from");
    // The same address in a new tab, which holds no stack: nothing it came from.
    await go({ project: null, screen: { kind: "wiki", contact: ids.owner, slug: "preferences/food" } });
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Food'`, 20_000);
    await app.renew();
    await foodAgain();
    assert.equal(await app.run(`document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a').getAttribute('href')`), "#/assistant/approved/you-0", "opened by its address: your own page");
    await clickWhenDrawn('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a');
    await app.until(`location.hash === '#/assistant/approved/you-0'`, 10_000);

    // A project's wiki beside them, as it was: Hive Review, Playbooks, the fixed Rules.
    const project = app.world.projects[0];
    await go({ project, screen: { kind: "wiki" } });
    await app.until(`!!document.querySelector('.wk .wk-bar .wk-hive')`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')`), false);
    assert.ok((await app.run(TEXT(".wk .wk-nav .wk-sh"))).includes("Playbooks"));
    // A group's, a blocked or an unknown contact's address: no wiki, said, with the way back (Review 1, m6).
    await go({ project: null, screen: { kind: "wiki", contact: ids.trustedGroup } });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'Groups use their members’ wikis' && !!document.querySelector('.wk nav.u-cr .u-cr-it:has(a[href^="#/assistant/approved/"])>.u-cr-a')`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.wk .wk-new, .wk .wk-nav')`), false, "nothing to write into");
    await go({ project: null, screen: { kind: "wiki", contact: "ctc_01JDAS0000000000000000ZZZZ" } });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'No contact at this address'`, 20_000);
    // A blocked contact's docs stay until Remove: the way to them again is said (Review 2, n1).
    cmd("assistant.contact.block", { contact: ids.readOnly });
    await go({ project: null, screen: { kind: "wiki", contact: ids.readOnly } });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'Unblock Jordan Lee to open their wiki'`, 20_000);
    cmd("assistant.contact.set_tier", { contact: ids.readOnly, access: { tier: "read_only" } });
    // A blocked group is told it uses its members' wikis, never to unblock a wiki it never had (S2 Polish M1).
    cmd("assistant.contact.block", { contact: ids.readOnlyGroup });
    await go({ project: null, screen: { kind: "wiki", contact: ids.readOnlyGroup } });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'Groups use their members’ wikis'`, 20_000);
    cmd("assistant.contact.set_tier", { contact: ids.readOnlyGroup, access: { tier: "read_only" } });

    // A contact with a live doc and an archived one (the stand-in's Omar): the row says 1 doc, Remove says both go (P2-1).
    // Then the stand-in goes while Omar's page is open, as a removed contact's would: nothing the page throws (a stale
    // read halts every later redraw), and the app goes on drawing.
    await app.listen();
    const heard = app.said.length;
    await app.run(`__pill.assistant.fixture({ wikis: true })`);
    await go({ project: null, screen: { kind: "assistant", tab: "approved", sel: "ctc_01JDAS00000000000000000005" } });
    await app.until(`document.querySelector('.ads[data-sec=wiki] .awiki .al2')?.textContent === '1 doc'`, 20_000);
    await clickWhenDrawn('button[aria-label="Remove Omar (driver)"]');
    await app.until(`document.querySelector('.arm .arw')?.textContent.trim() === 'Removes Omar (driver) and permanently deletes their 2 wiki docs.'`, 10_000);
    await app.run(`[...document.querySelectorAll('.arm button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
    await app.run(`__pill.assistant.clear()`);

    // A contact removed while a doc of theirs is open: the contact and its docs go in one flush, and the bar's doc part
    // reads the doc it last had rather than a `<Show>` gone false (Review 2, n4); the screen then says there is no one.
    await go({ project: null, screen: { kind: "wiki", contact: ids.trusted, slug: "trips/lisbon" } });
    await app.until(`document.getElementById('wk-dt')?.textContent === 'Lisbon' && document.querySelector('.wk .wk-bar .wk-bn')?.textContent === 'Lisbon'`, 20_000);
    cmd("contact.remove", { contact: ids.trusted });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'No contact at this address'`, 20_000);
    assert.equal(await app.run(`!!document.getElementById('wk-dt')`), false, "the doc is gone with its contact");
    // The same with a sub-wiki's overview open (S2 Polish M3): its status under the header goes with its contact, and
    // nothing throws.
    for (const [slug, title] of [["notes/index", "Notes"], ["notes/coffee", "Coffee"]])
      cmd("wiki.write", { contact: ids.readOnly, slug, title, summary: `About ${title}`, body: `# ${title}\n\nKept.`, expected_version: 0, change_summary: "New doc" });
    await go({ project: null, screen: { kind: "wiki", contact: ids.readOnly, folder: "notes" } });
    await app.until(`!!document.querySelector('.wk .wk-ovst')`, 20_000);
    cmd("contact.remove", { contact: ids.readOnly });
    await app.until(`document.querySelector('.wk .wk-unav p')?.textContent === 'No contact at this address'`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.wk .wk-ovst')`), false, "the overview is gone with its contact");

    // Back on the project's wiki after all of it: still a project's (what the page shows, said if it is not).
    await go({ project, screen: { kind: "wiki" } });
    const again = await app.until(`!!document.querySelector('.wk .wk-bar .wk-hive')`, 30_000).then(() => true, () => false);
    const errors = app.said.slice(heard).filter((m) => m.level === "error").map((m) => m.text.slice(0, 1200));
    assert.deepEqual(errors, [], "the page threw nothing when the open contact (and their open doc or overview) went");
    assert.ok(!app.said.slice(heard).some((m) => /REACTIVITY_HALTED/.test(m.text)), "no halted redraws");
    if (!again) assert.fail(`no Hive Review on the project's wiki again: ${await app.run(`JSON.stringify({ hash: location.hash, wk: document.querySelector('.wk')?.outerHTML.slice(0, 800) ?? null, main: document.querySelector('.main')?.className ?? null })`)}`);
    await wait(200);
  } finally {
    await app.close();
  }
});
