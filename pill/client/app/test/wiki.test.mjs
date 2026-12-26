// A project's wiki (spec 21; UNIFIED_SPEC 7.9, slices Wiki 4 to 7 and 9), as the member meets it: opened from the
// column and the project's menu, the seeded pages with their states, a page made and edited (its version goes up), a
// page that moved on while it was edited (the draft kept, the newer version loaded or written over on the member's
// word), pinned and unpinned, flagged out of date and marked checked, archived and shown again, its history read, all
// from the bar's Edit and its More; Hive Review started (its thread one tap away) and put on a schedule and off again,
// each choice sent as it is made; and the phone's list and pushed page. Nowhere a middle dot, an id or a command's
// name. Then the fixed Rules page (first, pinned, never archived, unpinned or moved, edited like any page) and the
// Playbooks sub-wiki (always there, its pages and sub-wikis inside, New playbook making `playbooks/<slug>`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const hubCmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const hubRead = (hub, name, args) => JSON.parse(execFileSync(HUB, ["read", name, JSON.stringify(args), "--data", hub]).toString()).result;
const step = (what) => console.log(`step: ${what}`);
/** Whether the hub refuses a command: said as `ok: false`, or as the command failing. */
const hubRefuses = (hub, name, args) => {
  try {
    return hubCmd(hub, name, args).ok === false;
  } catch {
    return true;
  }
};
const q = JSON.stringify;
const text = (sel) => `[...document.querySelectorAll(${q(sel)})].map(e => e.textContent.trim())`;
const click = (sel) => `(() => { const e = document.querySelector(${q(sel)}); if (!e || e.disabled) return false; e.click(); return true; })()`;
const clickText = (sel, words) => `(() => { const e = [...document.querySelectorAll(${q(sel)})].find(e => e.textContent.trim() === ${q(words)}); if (!e) return false; e.click(); return true; })()`;
const typeInto = (sel, words) =>
  `(() => { const e = document.querySelector(${q(sel)}); if (!e) return false; e.focus(); e.value = ${q(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** The open page's title: the page's heading on a computer, the bar's name on a phone (ruling 51); both are `#wk-dt`. */
const docTitle = `document.getElementById('wk-dt')?.textContent`;
/** A sub-wiki's name on its own screen (`#wk-ovt`). */
const ovTitle = `document.getElementById('wk-ovt')?.textContent`;
/** The bar's "Changed ... by ..." line for the open page (Wiki 4). */
const barChanged = `document.querySelector('.wk .wk-bar .wk-bc')?.textContent.trim()`;
/** The open page's one note line (out of date, needs review, archived), if any. */
const docNote = `document.querySelector('.wk .wk-doc .wk-note')`;
const rowNamed = (title) => `[...document.querySelectorAll('.wk .wk-row')].find(r => r.querySelector('.wk-rn')?.textContent === ${q(title)})`;
/** What must never show: a middle dot, an id, a command's or a cadence's name. */
const LEAK = /·|\b(wk|prj|thr|mem)_|wiki[._]|every_(15m|1h|6h|day|week)|review_start/;
const leaks = (sel) => `(() => { const t = [...document.querySelectorAll(${q(sel)})].map(e => e.textContent).join('\\n'); const m = t.match(${LEAK}); return m ? t.slice(Math.max(0, m.index - 40), m.index + 40) : ''; })()`;

/** A key pressed for real on what has focus: the browser's own activation of a button runs. */
async function press(app, key) {
  const k =
    key === "Enter"
      ? { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }
      : key === "Escape"
        ? { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }
        : { key: " ", code: "Space", windowsVirtualKeyCode: 32, text: " " };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k.key, code: k.code, windowsVirtualKeyCode: k.windowsVirtualKeyCode });
}

// The kit's menu (a popover on a computer, a sheet of rows on a phone): its items as `{ label, sub, off }`.
const MENU_ITEMS = `[...document.querySelectorAll('.u-menu .u-menu-i')].map(m => { const l = m.querySelector('.u-menu-l'); return { label: (l?.firstChild?.textContent ?? m.textContent).trim(), sub: l?.querySelector('.u-menu-s')?.textContent.trim() ?? '', off: m.getAttribute('aria-disabled') === 'true' || m.hasAttribute('data-disabled') }; })`;
/**
 * Opens the bar's "More" (the page's, or a sub-wiki's), and either picks the item named `pick` or reads them all and
 * closes it again with Escape. Its items as `{ label, sub, off }`.
 */
async function more(app, pick) {
  await app.until(`!!document.querySelector('.wk .wk-bar .wk-more')`);
  await app.run(`document.querySelector('.wk .wk-bar .wk-more').click()`);
  const items = await app.until(`(() => { const i = ${MENU_ITEMS}; return i.length > 0 && i; })()`);
  if (pick) {
    assert.ok(
      items.some((i) => i.label === pick && !i.off),
      `"${pick}" under More: ${q(items)}`,
    );
    await app.run(`[...document.querySelectorAll('.u-menu .u-menu-i')].find(m => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim() === ${q(pick)}).click()`);
  } else {
    // The menu takes the focus a frame after it opens (a press opened it): Escape once it is in.
    await app.until(`!!document.activeElement?.closest('[role=menu]')`, 5_000).catch(() => {});
    await press(app, "Escape");
  }
  await app.until(`!document.querySelector('.u-menu .u-menu-i')`).catch(async (e) => {
    // What is still open, and where the focus is, when a menu never closes.
    const at = await app.run(`({ menus: document.querySelectorAll('.u-menu').length, items: ${MENU_ITEMS}.map((i) => i.label), active: document.activeElement?.outerHTML.slice(0, 160) ?? null, hash: location.hash })`);
    throw new Error(`${e.message} (after ${pick ? `picking ${q(pick)}` : "Escape"})\n${q(at)}`);
  });
  return items;
}
/** The open page's version, as "History" under More says it ("Version 4"). */
async function versionShown(app) {
  const items = await more(app);
  const h = items.find((i) => i.label === "History" || i.label === "Hide history");
  assert.ok(h, `History under More: ${q(items)}`);
  return h.sub;
}

/**
 * The open page's version once it reaches `want`: a write lands in the hub first and in this device's copy a beat
 * after, so a check made straight after the hub said it waits for the copy (never for longer than `ms`).
 */
async function versionReached(app, want, ms = 10_000) {
  const end = Date.now() + ms;
  let v = await versionShown(app);
  while (v !== want && Date.now() < end) {
    await new Promise((r) => setTimeout(r, 300));
    v = await versionShown(app);
  }
  return v;
}

test("the wiki: pages made, edited, pinned, flagged, checked, archived and read back; Hive Review started and scheduled", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelector('.pjn')?.textContent === 'Cobalt'`);

    step("the project's menu has no Wiki, Icon or Usage (the column's row opens the Wiki); Overview is its first item, then Agent Activity");
    // The library's menu draws its items where it draws them: read by their own class wherever they are.
    const PJ_ITEMS = `[...document.querySelectorAll('.mi[role=menuitem], [data-slot=menu-item].mi')]`;
    await app.run(`document.querySelector('.pj [data-slot=menu-trigger], .pj .ib').click()`);
    await app.until(`${PJ_ITEMS}.some((m) => m.textContent.trim() === 'Agent Activity')`);
    const items = await app.run(`${PJ_ITEMS}.map((m) => m.textContent.trim())`);
    assert.deepEqual(items.slice(0, 2), ["Overview", "Agent Activity"], q(items));
    assert.ok(!items.includes("Wiki") && !items.includes("Icon") && !items.includes("Usage"), q(items));
    await press(app, "Escape");
    await app.until(`!${PJ_ITEMS}.length`);

    step("the column's Wiki row opens it, counting the page that wants a look");
    const wikiRow = `[...document.querySelectorAll('.col .row')].find(r => r.querySelector('.one')?.textContent.trim() === 'Wiki')`;
    await app.until(`!!${wikiRow}`);
    await app.until(`${wikiRow}.querySelector('.rc')?.textContent.trim() === '1'`, 15_000);
    await app.run(`${wikiRow}.click()`);
    await app.until(`/\\/wiki$/.test(location.hash) && !!document.querySelector('.main.wk')`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-barl h1')?.textContent`), "Wiki");

    step("the seeded pages: the fixed Rules page, then pinned first, the stale one marked by its word, the rest unmarked");
    const names = await app.until(`(${text(".wk .wk-nav .wk-row .wk-rn")}).length >= 4 && ${text(".wk .wk-nav .wk-row .wk-rn")}`, 15_000);
    assert.deepEqual(names.slice(0, 4), ["Rules", "Decisions", "Architecture", "Environments"], q(names));
    assert.equal(await app.run(`${rowNamed("Decisions")}.querySelector('.wk-pi') !== null`), true, "the pinned mark");
    assert.equal(await app.run(`${rowNamed("Environments")}.querySelector('.wk-fr')?.textContent.trim()`), "Stale");
    // A row ends in the pin or the freshness word alone: a fresh page shows nothing, and no row says its version (Wiki 4).
    assert.equal(await app.run(`${rowNamed("Architecture")}.querySelector('.wk-fr, .wk-pi')`), null, "fresh needs no mark in the list");
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-nav .wk-v').length`), 0, "no version in a row");
    // On a computer the first page, Rules, is open beside the list.
    await app.until(`${docTitle} === 'Rules'`);
    // No schedule until the member sets one: the one control has no loop and no title (Wiki 9).
    assert.deepEqual(await app.run(`(() => { const h = document.querySelector('.wk .wk-bar .wk-hive'); return [h?.textContent.trim(), h?.hasAttribute('data-scheduled'), h?.getAttribute('title'), document.querySelectorAll('.wk .wk-hive').length]; })()`), ["Hive Review", false, null, 1]);

    step("a stale page says why under its title; More holds Mark as checked and Flag as out of date");
    await app.run(`${rowNamed("Environments")}.click()`);
    await app.until(`${docTitle} === 'Environments' && /\\/wiki\\/environments$/.test(location.hash)`);
    assert.equal(await app.run(`${docNote}?.dataset.f`), "stale");
    assert.match(await app.run(`${docNote}?.textContent ?? ''`), /^Out of date\..*Staging moved to the new cluster/);
    const envMore = await more(app);
    assert.deepEqual(
      envMore.map((i) => i.label),
      ["History", "Pin to top of Wiki", "Pin to sidebar", "Move to", "Mark as checked", "Flag as out of date", "Archive"],
      q(envMore),
    );

    step("search filters the pages, said in the status under the field");
    await app.run(typeInto(".wk .wk-search input", "staging"));
    await app.until(`(${text(".wk .wk-nav .wk-hits .wk-row .wk-rn")}).join('|') === 'Environments'`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-nav .wk-st')?.textContent`), "1 doc");
    await app.run(typeInto(".wk .wk-search input", "nothing like this"));
    await app.until(`document.querySelector('.wk .wk-nav .wk-st')?.textContent === 'No docs match.' && !document.querySelector('.wk .wk-nav .wk-row')`);
    await app.run(typeInto(".wk .wk-search input", ""));
    await app.until(`document.querySelectorAll('.wk .wk-nav .wk-row').length >= 3`);

    step("a new page: the slug follows the title, a bad one is said, saved at version 1");
    await app.run(click(".wk .wk-bar .wk-new"));
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'New doc'`);
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Release Checklist"));
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed input[name=slug]').value`), "release-checklist");
    await app.run(typeInto(".wk .wk-ed input[name=slug]", "Bad Slug"));
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed input[name=slug]').value`), "bad slug", "typed lowercase");
    await app.until(`document.querySelector('.wk .wk-ed input[name=slug]').getAttribute('aria-invalid') === 'true'`);
    await app.run(typeInto(".wk .wk-ed input[name=slug]", "release-checklist"));
    // Saved without a summary: said in place, nothing sent.
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`[...document.querySelectorAll('.wk .wk-ed .wk-err')].some(e => e.textContent === 'Add a one-line summary')`);
    await app.run(typeInto(".wk .wk-ed input[name=summary]", "What has to be true before a release goes out"));
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed .wk-count').textContent`), "45/120");
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed input[name=summary]').maxLength`), 120);
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "- QA run green\n- Notes signed off"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`${docTitle} === 'Release Checklist' && /\\/wiki\\/release-checklist$/.test(location.hash) && !document.querySelector('.wk .wk-ed')`, 10_000);
    // A fresh page says nothing of its freshness: no note under its title, no word in its row.
    assert.equal(await app.run(`!${docNote} && !${rowNamed("Release Checklist")}?.querySelector('.wk-fr')`), true);
    await app.until(`${barChanged} === 'Changed just now by Sam'`);
    assert.ok((await app.run(`document.querySelector('.wk .wk-doc .wk-md').textContent`)).includes("QA run green"));
    assert.equal(await versionShown(app), "Version 1");
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.version, 1);

    step("edited: what changed is asked for, and the version goes up");
    await app.run(click(".wk .wk-bar .wk-edit"));
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'Edit doc'`);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-ed input[name=slug]').length`), 0, "a page keeps its slug");
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "- QA run green\n- Notes signed off\n- Rollback tested"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`[...document.querySelectorAll('.wk .wk-ed .wk-err')].some(e => e.textContent === 'Say what changed')`);
    await app.run(typeInto(".wk .wk-ed input[name=change]", "Added the rollback check"));
    await app.run(typeInto(".wk .wk-ed input[name=replaces]", "Rollback was not checked before"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`!document.querySelector('.wk .wk-ed') && (document.querySelector('.wk .wk-doc .wk-md')?.textContent ?? '').includes('Rollback tested')`, 10_000);
    assert.equal(await versionShown(app), "Version 2");

    step("a page that moved on while it was edited: the draft is kept, and written over it only when asked");
    await app.run(click(".wk .wk-bar .wk-edit"));
    await app.until(`!!document.querySelector('.wk .wk-ed textarea[name=body]')`);
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "Mine: the checklist as I want it"));
    await app.run(typeInto(".wk .wk-ed input[name=change]", "My rewrite"));
    let w = hubCmd(app.hub, "wiki.write", { project, slug: "release-checklist", summary: "What has to be true before a release goes out", body: "Theirs: written elsewhere", expected_version: 2, change_summary: "Written elsewhere" });
    assert.equal(w.ok, true, q(w));
    await app.until(`/changed to v3/.test(document.querySelector('.wk .wk-conf')?.textContent ?? '')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed textarea[name=body]').value`), "Mine: the checklist as I want it", "the draft is untouched");
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.body, "Theirs: written elsewhere", "nothing written over it yet");
    await app.run(click(".wk .wk-conf .wk-keep"));
    await app.until(`!document.querySelector('.wk .wk-ed')`, 10_000);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.body, "Mine: the checklist as I want it");
    assert.equal(await versionReached(app, "Version 4"), "Version 4");
    // Again, and this time the newer version is loaded into the editor instead: the draft is dropped on the member's word.
    await app.run(click(".wk .wk-bar .wk-edit"));
    await app.until(`!!document.querySelector('.wk .wk-ed textarea[name=body]')`);
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "A draft to drop"));
    w = hubCmd(app.hub, "wiki.write", { project, slug: "release-checklist", summary: "What has to be true before a release goes out", body: "Theirs again", expected_version: 4, change_summary: "Written elsewhere again" });
    assert.equal(w.ok, true, q(w));
    await app.until(`/changed to v5/.test(document.querySelector('.wk .wk-conf')?.textContent ?? '')`, 10_000);
    await app.run(click(".wk .wk-conf .wk-load"));
    await app.until(`document.querySelector('.wk .wk-ed textarea[name=body]')?.value === 'Theirs again' && !document.querySelector('.wk .wk-conf')`);
    await app.run(clickText(".wk .wk-ed button", "Cancel"));
    await app.until(`!document.querySelector('.wk .wk-ed') && (document.querySelector('.wk .wk-doc .wk-md')?.textContent ?? '').includes('Theirs again')`);
    assert.equal(await versionShown(app), "Version 5");

    step("history from More: each version with who wrote it, why, what it replaced; one opened shows what it said");
    await more(app, "History");
    await app.until(`document.querySelectorAll('.wk .wk-rev').length === 5`, 10_000);
    const revs = await app.run(`[...document.querySelectorAll('.wk .wk-rev')].map(r => [r.querySelector('.wk-v').textContent, r.querySelector('.wk-rc').textContent, r.querySelector('.wk-rm').textContent])`);
    assert.deepEqual(revs.map((r) => r[0]), ["v5", "v4", "v3", "v2", "v1"]);
    assert.equal(revs[1][1], "My rewrite");
    assert.equal(revs[3][1], "Added the rollback check");
    assert.equal(revs[4][1], "New doc");
    assert.ok(revs.every((r) => /^Sam\b/.test(r[2])), q(revs));
    assert.ok((await app.run(text(".wk .wk-sup"))).some((s) => s === "Replaced Rollback was not checked before"));
    await app.run(`[...document.querySelectorAll('.wk .wk-rev')].at(-1).click()`);
    await app.until(`(document.querySelector('.wk .wk-old .wk-md')?.textContent ?? '').includes('Notes signed off')`);
    assert.equal(await app.run(`[...document.querySelectorAll('.wk .wk-rev')].at(-1).getAttribute('aria-expanded')`), "true");
    await more(app, "Hide history");
    await app.until(`!document.querySelector('.wk .wk-hist')`);

    step("pinned and unpinned from the page's More");
    await more(app, "Pin to top of Wiki");
    await app.until(`!!${rowNamed("Release Checklist")}?.querySelector('.wk-pi')`);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.pinned, true);
    await more(app, "Unpin from top");
    await app.until(`!!${rowNamed("Release Checklist")} && !${rowNamed("Release Checklist")}.querySelector('.wk-pi')`);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.pinned, false);

    step("flagged out of date with a reason, then marked as checked");
    await more(app, "Flag as out of date");
    await app.until(`document.activeElement === document.querySelector('.wk .wk-ff input')`);
    await app.run(`document.querySelector('.wk .wk-ff button[type=submit]').click()`);
    await app.until(`document.querySelector('.wk .wk-why')?.textContent === 'Say what is out of date.'`);
    await app.run(typeInto(".wk .wk-ff input", "The QA step names the old suite"));
    await app.run(`document.querySelector('.wk .wk-ff button[type=submit]').click()`);
    await app.until(`${docNote}?.dataset.f === 'stale' && /The QA step names the old suite/.test(${docNote}?.textContent ?? '') && !document.querySelector('.wk .wk-ff')`, 10_000);
    assert.equal(await app.run(`${rowNamed("Release Checklist")}.querySelector('.wk-fr')?.textContent.trim()`), "Stale");
    await app.until(`${wikiRow}.querySelector('.rc')?.textContent.trim() === '2'`);
    await more(app, "Mark as checked");
    await app.until(`!${docNote} && !${rowNamed("Release Checklist")}.querySelector('.wk-fr')`, 10_000);
    await app.until(`${wikiRow}.querySelector('.rc')?.textContent.trim() === '1'`);

    step("archived: gone from the list until Show archived, then unarchived");
    await more(app, "Archive");
    await app.until(`!${rowNamed("Release Checklist")} && !!document.querySelector('.wk .wk-arch .u-switch')`, 10_000);
    // Still open, as archived, with Unarchive in place of Edit; its More has History and Unarchive alone.
    assert.match(await app.run(`${docNote}?.textContent ?? ''`), /Archived\. Unarchive it to change it\./);
    assert.ok(await app.run(`!!document.querySelector('.wk .wk-bar .wk-unarch') && !document.querySelector('.wk .wk-bar .wk-edit')`));
    assert.deepEqual((await more(app)).map((i) => i.label), ["History", "Unarchive"]);
    await app.run(click(".wk .wk-arch .u-switch"));
    await app.until(`${rowNamed("Release Checklist")}?.querySelector('.wk-fr')?.textContent.trim() === 'Archived'`);
    await app.run(click(".wk .wk-bar .wk-unarch"));
    await app.until(`!!document.querySelector('.wk .wk-bar .wk-edit') && !document.querySelector('.wk .wk-arch')`, 10_000);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.archived, false);

    step("a new page on an archived page's slug: said in words, with Unarchive, and nothing sent");
    let r = hubCmd(app.hub, "wiki.archive", { project, slug: "release-checklist" });
    assert.equal(r.ok, true, q(r));
    // Show archived is still on from before: the row stays, marked archived.
    await app.until(`${rowNamed("Release Checklist")}?.querySelector('.wk-fr')?.textContent.trim() === 'Archived'`, 10_000);
    await app.run(click(".wk .wk-bar .wk-new"));
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'New doc'`);
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Release Checklist"));
    await app.until(`(document.querySelector('.wk .wk-ed .wk-archd p')?.textContent ?? '') === 'An archived doc, Release Checklist, uses this slug.'`);
    assert.equal(await app.run(leaks(".wk .wk-ed")), "");
    await app.run(typeInto(".wk .wk-ed input[name=summary]", "Another checklist"));
    await app.run(click(".wk .wk-ed .wk-save"));
    assert.equal(await app.run(`!!document.querySelector('.wk .wk-ed')`), true, "not sent");
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.version, 5);
    // Another slug: the note goes.
    await app.run(typeInto(".wk .wk-ed input[name=slug]", "release-checklist-two"));
    await app.until(`!document.querySelector('.wk .wk-ed .wk-archd')`);
    await app.run(typeInto(".wk .wk-ed input[name=slug]", "release-checklist"));
    await app.until(`!!document.querySelector('.wk .wk-ed .wk-archd .wk-unarch')`);
    // A typed draft is never dropped without saying so.
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed .wk-archd .wk-unarch').textContent.trim()`), "Unarchive and drop draft");
    await app.run(click(".wk .wk-ed .wk-archd .wk-unarch"));
    // The page opens at once; its Edit comes when the unarchived row has arrived.
    await app.until(`${docTitle} === 'Release Checklist' && /\\/wiki\\/release-checklist$/.test(location.hash) && !document.querySelector('.wk .wk-ed') && !!document.querySelector('.wk .wk-bar .wk-edit')`, 10_000);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.archived, false);

    step("an edit of a page archived meanwhile: refused as archived, then unarchived and saved");
    assert.equal(await app.run(click(".wk .wk-bar .wk-edit")), true, "Edit is there");
    await app.until(`!!document.querySelector('.wk .wk-ed textarea[name=body]')`);
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "Theirs again, and the sign-off"));
    await app.run(typeInto(".wk .wk-ed input[name=change]", "Added the sign-off"));
    r = hubCmd(app.hub, "wiki.archive", { project, slug: "release-checklist" });
    assert.equal(r.ok, true, q(r));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`(document.querySelector('.wk .wk-ed .wk-archd p')?.textContent ?? '') === 'This doc was archived. Unarchive it to save your changes.'`, 10_000);
    assert.equal(await app.run(leaks(".wk .wk-ed")), "");
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page.version, 5, "nothing written");
    await app.run(click(".wk .wk-ed .wk-archd .wk-unarch"));
    await app.until(`!document.querySelector('.wk .wk-ed') && (document.querySelector('.wk .wk-doc .wk-md')?.textContent ?? '').includes('and the sign-off')`, 10_000);
    assert.equal(await versionShown(app), "Version 6");
    const saved = hubRead(app.hub, "wiki.read", { project, slug: "release-checklist" }).page;
    assert.equal(saved.archived, false);
    assert.equal(saved.body, "Theirs again, and the sign-off");

    step("nothing on the wiki names an id or a command");
    assert.equal(await app.run(leaks(".main.wk")), "");

    step("Hive Review: the kit's sheet, what a review does, Start, and the thread one tap away");
    const SHEET = `document.querySelector('.u-sheet.wkr-sheet')`;
    const CAD = `document.querySelector('.wkr .wkr-cad select')`;
    await app.run(click(".wk .wk-bar .wk-hive"));
    await app.until(`!!${CAD}`);
    assert.equal(await app.run(`${SHEET}.tagName === 'DIALOG' || ${SHEET}.getAttribute('role') === 'dialog'`), true, "a dialog");
    assert.equal(await app.run(`document.getElementById(${SHEET}.getAttribute('aria-labelledby'))?.textContent`), "Hive Review");
    assert.equal(await app.run(`document.querySelector('.wkr .wkr-does')?.getAttribute('aria-label')`), "What a review does");
    assert.equal((await app.run(text(".wkr .wkr-does li"))).length, 4);
    const cadences = await app.run(`[...${CAD}.options].map(o => o.textContent.trim())`);
    assert.deepEqual(cadences, ["Off", "Every 15 minutes", "Every hour", "Every 6 hours", "Every day", "Every week"]);
    assert.equal(await app.run(`${CAD}.selectedOptions[0]?.textContent.trim()`), "Off", "off until the member turns it on");
    // A choice is sent as it is made: the sheet has no Save (Wiki 9).
    assert.equal(await app.run(`[...${SHEET}.querySelectorAll('button')].some(b => b.textContent.trim() === 'Save')`), false);
    // The way to the review's thread is there from the first, dimmed until a review has run.
    assert.deepEqual(await app.run(`(() => { const o = document.querySelector('.wkr .wkr-open'); return [o?.textContent.trim(), o?.getAttribute('aria-disabled')]; })()`), ["Open the last review", "true"]);
    assert.equal(await app.run(`document.activeElement === document.querySelector('.wkr .wkr-start')`), true, "the focus starts on Start");
    await app.run(click(".wkr .wkr-start"));
    await app.until(`/^(Started|Already running)$/.test(document.querySelector('.wkr .wkr-said')?.textContent.trim() ?? '') && document.querySelector('.wkr .wkr-open')?.getAttribute('aria-disabled') === null`, 15_000);
    assert.equal(await app.run(`document.querySelector('.wkr .wkr-open').textContent.trim()`), "Open the review thread");
    assert.equal(await app.run(leaks(".wkr")), "");
    const schedule = hubRead(app.hub, "wiki.index", { project }).schedule;
    assert.ok(schedule?.last_thread, q(schedule));
    assert.equal(schedule.cadence ?? "off", "off", "starting one run sets no schedule");
    await app.run(click(".wkr .wkr-open"));
    await app.until(`!document.querySelector('.wkr') && location.hash.endsWith('/t/' + ${q(schedule.last_thread)})`, 10_000);

    step("Run on schedule: sent as chosen, said by the bar's control, and turned off again");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`!!document.querySelector('.wk .wk-bar .wk-hive')`);
    await app.run(click(".wk .wk-bar .wk-hive"));
    await app.until(`!!${CAD}`);
    // The last review is one tap away from then on.
    assert.deepEqual(await app.run(`(() => { const o = document.querySelector('.wkr .wkr-open'); return [o?.textContent.trim(), o?.getAttribute('aria-disabled')]; })()`), ["Open the last review", null]);
    // Off: no "Disable when inactive", there being nothing to skip; a cadence picked brings it.
    assert.equal(await app.run(`!!document.querySelector('.wkr .wkr-sw')`), false, "no switch while the schedule is off");
    // Watched every few milliseconds from the pick until the hub's row is in: the select never goes back to Off while
    // the choice is on its way (it is drawn at once from the command, `@pill/sync`'s prediction).
    // "Disable when inactive" is read with it: once it shows, it stays.
    await app.run(`(() => { const s = ${CAD}; const seen = (window.__cadSeen = []); const sw = (window.__swSeen = []); window.__cadTick = setInterval(() => { const c = document.querySelector('.wkr .wkr-cad select'); seen.push(c ? c.value : null); sw.push(!!document.querySelector('.wkr .wkr-sw [role=switch]')); }, 4); s.value = 'every_day'; s.dispatchEvent(new Event('change', { bubbles: true })); seen.push(s.value); return true; })()`);
    for (let i = 0; i < 100 && hubRead(app.hub, "wiki.index", { project }).schedule?.cadence !== "every_day"; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(hubRead(app.hub, "wiki.index", { project }).schedule.cadence, "every_day");
    // Disable when inactive: on until turned off, with its help mark, sent as it is turned (the cadence kept).
    const ina = `document.querySelector('.wkr .wkr-sw [role=switch]')`;
    await app.until(`!!${ina}`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    const cadSeen = await app.run(`(() => { clearInterval(window.__cadTick); return window.__cadSeen; })()`);
    assert.ok(cadSeen.length > 2 && cadSeen.every((v) => v === "every_day"), `never back to Off: ${q(cadSeen.filter((v) => v !== "every_day").slice(0, 5))} of ${cadSeen.length}`);
    const swSeen = await app.run(`window.__swSeen`);
    const swFrom = swSeen.indexOf(true);
    assert.ok(swFrom >= 0 && swSeen.slice(swFrom).every(Boolean), `Disable when inactive shows and stays: first at ${swFrom} of ${swSeen.length}, then ${q(swSeen.slice(swFrom).filter((v) => !v).length)} gone`);
    assert.equal(await app.run(`${ina}.getAttribute('aria-checked')`), "true", "on by default");
    assert.equal(await app.run(`document.getElementById('wkr-skip')?.textContent`), "Disable when inactive");
    assert.ok(await app.run(`!!document.querySelector('.wkr .wkr-sw .inf[aria-label="Disable Wiki review when inactive help"]')`), "its help mark");
    await app.run(`${ina}.click()`);
    for (let i = 0; i < 100 && hubRead(app.hub, "wiki.index", { project }).schedule?.skip_when_inactive !== false; i++) await new Promise((r) => setTimeout(r, 100));
    const offSched = hubRead(app.hub, "wiki.index", { project }).schedule;
    assert.equal(offSched.skip_when_inactive, false, q(offSched));
    assert.equal(offSched.cadence, "every_day", "the cadence kept");
    await app.until(`${ina}.getAttribute('aria-checked') === 'false'`, 10_000);
    await app.run(`${ina}.click()`);
    for (let i = 0; i < 100 && (hubRead(app.hub, "wiki.index", { project }).schedule?.skip_when_inactive ?? true) !== true; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(hubRead(app.hub, "wiki.index", { project }).schedule.skip_when_inactive ?? true, true);
    await app.until(`${ina}.getAttribute('aria-checked') === 'true'`, 10_000);
    assert.equal(await app.run(leaks(".wkr")), "");
    // While a schedule is on the bar's one control carries a loop and says how often in its title.
    await app.until(`document.querySelector('.wk .wk-bar .wk-hive')?.getAttribute('title') === 'Scheduled every day' && !!document.querySelector('.wk .wk-bar .wk-hive .wk-loop')`, 10_000);
    await app.run(`${SHEET}.querySelector('.u-sheet-x[aria-label="Close"]').click()`);
    await app.until(`!document.querySelector('.wkr')`);
    // The focus comes back once the page lets it (the kit's refocus waits out the modal's inert, frame by frame).
    await app.until(`document.activeElement === document.querySelector('.wk .wk-bar .wk-hive')`, 5_000).catch(async (e) => {
      const at = await app.run(`({ active: document.activeElement?.outerHTML.slice(0, 160) ?? null, inert: [...document.querySelectorAll('[inert]')].map((x) => x.className).slice(0, 6), sheets: document.querySelectorAll('.u-sheet').length, hive: document.querySelectorAll('.wk .wk-bar .wk-hive').length })`);
      throw new Error(`the focus back on Hive Review: ${e.message}\n${q(at)}`);
    });
    assert.equal(await app.run(leaks(".main.wk")), "");
    // The control opens the same sheet, at the saved cadence.
    await app.run(click(".wk .wk-bar .wk-hive"));
    await app.until(`${CAD}?.value === 'every_day'`);
    await app.run(`(() => { const s = ${CAD}; s.value = 'off'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`!document.querySelector('.wk .wk-bar .wk-hive').hasAttribute('data-scheduled') && !document.querySelector('.wk .wk-bar .wk-hive').hasAttribute('title')`, 10_000);
    await press(app, "Escape");
    await app.until(`!document.querySelector('.wkr')`);
    assert.equal(hubRead(app.hub, "wiki.index", { project }).schedule.cadence ?? "off", "off");

    step("Run on schedule: a refused pick never undoes a later one on its way, and says Not saved once");
    await app.run(click(".wk .wk-bar .wk-hive"));
    await app.until(`${CAD}?.value === 'off'`);
    // Each command sent and whether the hub took it, and each time the toast came up saying Not saved.
    await app.run(`(() => {
      const p = __pill.the();
      window.__answered = [];
      window.__notSaved = 0;
      window.__nsOn = false;
      if (!p.__answerSpy) {
        const o = p.send.bind(p);
        p.__answerSpy = true;
        p.send = (n, a, x) => { const r = o(n, a, x); r.answer.then((ans) => window.__answered.push([n, a, !!ans.ok])); return r; };
      }
      window.__nsObs = new MutationObserver(() => {
        const t = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-t');
        const on = t?.textContent === 'Not saved';
        if (on && !window.__nsOn) window.__notSaved++;
        window.__nsOn = on;
      });
      window.__nsObs.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
      return true;
    })()`);
    // A cadence the hub does not know (refused), then Every hour before its answer comes: the select stays on Every hour.
    await app.run(`(() => {
      const s = ${CAD};
      const o = document.createElement('option');
      o.value = 'bogus';
      o.textContent = 'refused';
      s.append(o);
      s.value = 'bogus';
      s.dispatchEvent(new Event('change', { bubbles: true }));
      s.value = 'every_1h';
      s.dispatchEvent(new Event('change', { bubbles: true }));
      o.remove();
      const seen = (window.__cadSeen = [s.value]);
      window.__cadTick = setInterval(() => seen.push(document.querySelector('.wkr .wkr-cad select')?.value ?? null), 4);
      return true;
    })()`);
    for (let i = 0; i < 100 && hubRead(app.hub, "wiki.index", { project }).schedule?.cadence !== "every_1h"; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(hubRead(app.hub, "wiki.index", { project }).schedule.cadence, "every_1h", "the later pick kept");
    await app.until(`window.__answered.filter(([n]) => n === 'wiki.review_schedule_set').length === 2`, 10_000);
    await new Promise((r) => setTimeout(r, 400));
    const refusedSeen = await app.run(`(() => { clearInterval(window.__cadTick); window.__nsObs.disconnect(); return window.__cadSeen; })()`);
    assert.ok(refusedSeen.length > 2 && refusedSeen.every((v) => v === "every_1h"), `never off Every hour: ${q(refusedSeen.filter((v) => v !== "every_1h").slice(0, 5))} of ${refusedSeen.length}`);
    assert.deepEqual(
      await app.run(`window.__answered.filter(([n]) => n === 'wiki.review_schedule_set').map(([, a, ok]) => [a.cadence, ok])`),
      [["bogus", false], ["every_1h", true]],
      "the unknown cadence refused, Every hour taken",
    );
    assert.equal(await app.run(`window.__notSaved`), 1, "Not saved, once");
    assert.equal(await app.run(`${CAD}.value`), "every_1h");
    // Off again, for what follows.
    await app.run(`(() => { const s = ${CAD}; s.value = 'off'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    for (let i = 0; i < 100 && (hubRead(app.hub, "wiki.index", { project }).schedule?.cadence ?? "off") !== "off"; i++) await new Promise((r) => setTimeout(r, 100));
    await press(app, "Escape");
    await app.until(`!document.querySelector('.wkr')`);

    step("a phone: the list pushed from the project with its Back, then a page pushed with a way back");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`!!document.querySelector('.wk.wk-ph') && document.querySelectorAll('.wk .wk-nav .wk-row').length >= 4 && !document.querySelector('.wk .wk-pane')`);
    // The root's bar: Back out of the wiki, "Wiki" in the bar's voice, a quiet Hive Review, New doc (Wiki 6; #31374).
    assert.deepEqual(await app.run(`[document.querySelector('.wk .wk-bar .wk-pushn')?.textContent, !!document.querySelector('.wk .wk-bar .wk-back'), !!document.querySelector('.wk .wk-bar .wk-hive.wk-quiet'), !!document.querySelector('.wk .wk-bar .wk-new')]`), ["Wiki", true, true, true]);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true, "nothing wider than the phone");
    await app.run(`${rowNamed("Architecture")}.click()`);
    await app.until(`${docTitle} === 'Architecture' && !document.querySelector('.wk .wk-nav')`);
    // The pushed page: Back, its title in the bar alone, and no Hive Review; the body ends in About this doc.
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-pushn')?.id`), "wk-dt");
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-hive, .wk .wk-doc .wk-dh h2').length`), 0);
    assert.equal(await app.run(`document.querySelector('.wk .wk-back')?.getAttribute('aria-label')`), "Back to Wiki");
    assert.equal(await app.run(`document.querySelector('.wk .wk-doc .wk-about h3')?.textContent`), "About this doc");
    // On the phone Edit is the first item under More.
    assert.equal((await more(app))[0]?.label, "Edit");
    assert.equal(await app.run(leaks(".main.wk")), "");
    await app.run(click(".wk .wk-back"));
    await app.until(`!!document.querySelector('.wk .wk-nav') && !document.querySelector('.wk .wk-pane') && /\\/wiki$/.test(location.hash)`);
    // A new page on a phone is a screen of its own too, and Cancel goes back to the list.
    await app.run(click(".wk .wk-bar .wk-new"));
    await app.until(`!!document.querySelector('.wk .wk-ed') && !document.querySelector('.wk .wk-nav')`);
    await app.run(clickText(".wk .wk-ed button", "Cancel"));
    await app.until(`!!document.querySelector('.wk .wk-nav') && !document.querySelector('.wk .wk-ed')`);
  } finally {
    await app.close();
  }
});

test("the wiki's fixed Rules page and its Playbooks sub-wiki: Rules first and pinned, playbooks inside it, New playbook", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`!!document.querySelector('.main.wk') && document.querySelectorAll('.wk .wk-nav .wk-row').length >= 4`, 15_000);
    /** A top-level sub-wiki's section in the list, by its path. */
    const section = (path) => `document.querySelector('.wk .wk-nav .wk-sec:has(> .wk-shr > .wk-sh a.wk-shl[href$=${q(encodeURIComponent(path + "/"))}])')`;
    /** A section's own chevron, at its heading row's end: it opens or closes the section in place. */
    const secChev = (path) => `${section(path)}.querySelector(':scope > .wk-shr > button.wk-nc')`;
    const sectionRows = (path) => `[...(${section(path)}?.querySelectorAll(':scope > .wk-list > li > .wk-row .wk-rn') ?? [])].map(e => e.textContent)`;
    /** A nested sub-wiki's row in the list: its name link (`.wk-nn`) and its chevron (`.wk-nc`). */
    const nest = (path) => `[...document.querySelectorAll('.wk .wk-nav .wk-nest')].find(n => n.querySelector(':scope > .wk-nr > a.wk-nn')?.getAttribute('href')?.endsWith(${q(encodeURIComponent(path + "/"))}))`;
    const topRows = `[...document.querySelectorAll('.wk .wk-nav > .wk-list.wk-top > li > .wk-row .wk-rn')].map(e => e.textContent)`;

    step("Rules: first in the list, pinned by its mark alone, and open beside it");
    const first = `document.querySelector('.wk .wk-nav > .wk-list.wk-top > li:first-child > .wk-row')`;
    assert.equal(await app.run(`${first}?.querySelector('.wk-rn')?.textContent`), "Rules");
    assert.equal(await app.run(`${first}.hasAttribute('data-fixed') && !!${first}.querySelector('svg.wk-pi')`), true, "the pin mark");
    assert.equal(await app.run(`${first}.querySelector('.wk-tag, .wk-fr')`), null, "no badge in words");
    await app.until(`${docTitle} === 'Rules'`);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "rules" }).page.pinned, true);

    step("Rules: never archived, unpinned or moved; edited and its history read as any page's");
    const rulesMore = await more(app);
    const item = (label) => rulesMore.find((i) => i.label === label);
    assert.equal(item("Unpin from top")?.off, true, q(rulesMore));
    // Rules pins to the sidebar freely: apart from its prompt pin, which never moves.
    assert.equal(item("Pin to sidebar")?.off, false, q(rulesMore));
    assert.deepEqual([item("Move to")?.off, item("Move to")?.sub], [true, "Rules stays at the top"], q(rulesMore));
    assert.equal(item("Archive")?.off, true, q(rulesMore));
    assert.equal(item("History")?.off, false, q(rulesMore));
    assert.equal(rulesMore.some((i) => /^Delete/.test(i.label)), false, q(rulesMore));
    assert.ok(await app.run(`!!document.querySelector('.wk .wk-bar .wk-edit') && !document.querySelector('.wk .wk-bar .wk-unarch')`));
    // Its two sections drawn as headings; its title not said twice.
    const heads = await app.until(`(() => { const h = [...document.querySelectorAll('.wk .wk-doc .wk-md :is(h1,h2,h3)')].map(e => e.textContent.trim()); return h.length >= 2 && h; })()`, 10_000);
    assert.ok(heads.some((h) => h.startsWith("Ask before")) && heads.some((h) => h.startsWith("How to work")), q(heads));
    assert.ok(!heads.some((h) => h === "Rules"), q(heads));
    // The hub refuses them too.
    assert.equal(hubRefuses(app.hub, "wiki.archive", { project, slug: "rules" }), true);
    assert.equal(hubRefuses(app.hub, "wiki.pin", { project, slug: "rules", pinned: false }), true);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "rules" }).page.archived, false);

    step("Rules edited through the usual flow: what changed asked for, the version goes up");
    const before = hubRead(app.hub, "wiki.read", { project, slug: "rules" }).page.version;
    assert.equal(item("History")?.sub, `Version ${before}`);
    await app.run(click(".wk .wk-bar .wk-edit"));
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'Edit doc'`);
    const body = await app.run(`document.querySelector('.wk .wk-ed textarea[name=body]').value`);
    assert.match(body, /## Ask before/);
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", `${body.trimEnd()}\n- Run the linter before a commit.\n`));
    await app.run(typeInto(".wk .wk-ed input[name=change]", "Added the linter rule"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`!document.querySelector('.wk .wk-ed') && (document.querySelector('.wk .wk-doc .wk-md')?.textContent ?? '').includes('Run the linter')`, 10_000);
    assert.equal(await versionShown(app), `Version ${before + 1}`);
    const rules = hubRead(app.hub, "wiki.read", { project, slug: "rules" }).page;
    assert.match(rules.body, /Run the linter before a commit/);
    assert.equal(rules.pinned, true);

    step("Playbooks: always there as a section, its heading a link to its screen, closed beside Rules; its chevron opens it in place");
    await app.until(`!!${section("playbooks")}`);
    assert.equal(await app.run(`${section("playbooks")}.querySelector('.wk-sh .wk-nt').textContent`), "Playbooks");
    // One disclosure control, at the heading row's end, outside the heading's link; the section starts closed.
    assert.equal(await app.run(`${section("playbooks")}.querySelectorAll('.wk-sh button, .wk-sh [aria-expanded], a.wk-shl .wk-chv').length`), 0);
    assert.deepEqual(await app.run(`[${secChev("playbooks")}.getAttribute('aria-expanded'), ${secChev("playbooks")}.getAttribute('aria-label'), ${section("playbooks")}.hasAttribute('data-open')]`), ["false", "Open Playbooks", false]);
    assert.equal(await app.run(`${section("playbooks")}.querySelector(':scope > .wk-nil, :scope > .wk-list')`), null, "closed: nothing under it");
    const hashBefore = await app.run(`location.hash`);
    await app.run(`${secChev("playbooks")}.click()`);
    await app.until(`${secChev("playbooks")}.getAttribute('aria-expanded') === 'true' && ${section("playbooks")}.querySelector(':scope > .wk-nil')?.textContent === 'No docs yet'`);
    assert.equal(await app.run(`${secChev("playbooks")}.getAttribute('aria-controls') === ${section("playbooks")}.querySelector(':scope > .wk-nil').id`), true);
    assert.equal(await app.run(`location.hash`), hashBefore, "opened in place: Rules stays on show");
    assert.equal(await app.run(docTitle), "Rules");
    assert.deepEqual(await app.run(sectionRows("playbooks")), []);

    step("pages in sub-wikis sit in them, nested sub-wikis first and closed");
    let w = hubCmd(app.hub, "wiki.write", { project, slug: "playbooks/deploy", title: "Deploy", summary: "How a release goes out", body: "1. Build.\n2. Ship.", expected_version: 0, change_summary: "New page" });
    assert.equal(w.ok, true, q(w));
    w = hubCmd(app.hub, "wiki.write", { project, slug: "playbooks/release/hotfix", title: "Hotfix", summary: "Ship a fix fast", body: "Cherry-pick, then ship.", expected_version: 0, change_summary: "New page" });
    assert.equal(w.ok, true, q(w));
    await app.until(`(${sectionRows("playbooks")}).includes('Deploy') && !!${nest("playbooks/release")}`, 10_000);
    assert.equal(await app.run(`${section("playbooks")}.contains(${nest("playbooks/release")})`), true, "Release is inside Playbooks");
    assert.equal(await app.run(`${nest("playbooks/release")}.querySelector('.wk-nn .wk-nt').textContent`), "Release");
    // Inside a sub-wiki its sub-wikis come first, then its pages (A19).
    assert.equal(await app.run(`(() => { const l = [...${section("playbooks")}.querySelector(':scope > .wk-list').children]; return l.indexOf(${nest("playbooks/release")}) < l.findIndex(li => li.querySelector(':scope > .wk-row')); })()`), true);
    const chev = `${nest("playbooks/release")}.querySelector('.wk-nc')`;
    assert.deepEqual(await app.run(`[${chev}.tagName, ${chev}.getAttribute('aria-expanded'), ${chev}.getAttribute('aria-label')]`), ["BUTTON", "false", "Open Release"], "nested sub-wikis start closed");
    assert.equal(await app.run(`${nest("playbooks/release")}.querySelectorAll('.wk-row').length`), 0);
    const top = await app.run(topRows);
    assert.ok(!top.includes("Deploy") && !top.includes("Hotfix") && top[0] === "Rules", q(top));

    step("a nested sub-wiki opens and closes in place from the keyboard, the focus kept on its chevron");
    await app.run(`${chev}.focus()`);
    await press(app, "Enter");
    await app.until(`${chev}.getAttribute('aria-expanded') === 'true' && [...${nest("playbooks/release")}.querySelectorAll('.wk-row .wk-rn')].map(e => e.textContent).join() === 'Hotfix'`);
    assert.equal(await app.run(`document.activeElement === ${chev}`), true, "focus stays on the chevron");
    assert.equal(await app.run(`${chev}.getAttribute('aria-label')`), "Close Release");
    await press(app, " ");
    await app.until(`${chev}.getAttribute('aria-expanded') === 'false' && !${nest("playbooks/release")}.querySelector('.wk-row')`);

    step("a page opened by its address opens the sub-wikis it is in");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "playbooks/release/hotfix" } })`);
    await app.until(`${docTitle} === 'Hotfix' && ${chev}.getAttribute('aria-expanded') === 'true'`, 10_000);
    assert.equal(await app.run(`${nest("playbooks/release")}.querySelector('.wk-row[aria-current=page] .wk-rn')?.textContent`), "Hotfix");
    // The trail above its title: one link a sub-wiki, from the top down.
    assert.deepEqual(await app.run(text(".wk .wk-doc .wk-trail a.wk-tl")), ["Playbooks", "Release"]);

    step("New playbook from the Playbooks screen: made in playbooks/, opened for writing, saved at version 1");
    await app.run(`${section("playbooks")}.querySelector('a.wk-shl').click()`);
    await app.until(`${ovTitle} === 'Playbooks' && location.hash.endsWith('/wiki/' + ${q(encodeURIComponent("playbooks/"))})`);
    await app.until(`document.activeElement?.id === 'wk-ovt'`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-bc')?.textContent.trim()`), "2 docs, 1 sub-wiki");
    const pbMore = await more(app);
    assert.ok(!pbMore.some((i) => i.label === "Move folder"), `Playbooks stays where it is: ${q(pbMore)}`);
    await more(app, "New playbook");
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'New playbook'`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed .wk-sp')?.textContent.trim()`), "playbooks/");
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Build and review"));
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed input[name=slug]').value`), "build-and-review");
    await app.run(typeInto(".wk .wk-ed input[name=summary]", "Implement, review, audit, fix, review again"));
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "1. Implement.\n2. Review."));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`${docTitle} === 'Build and review' && location.hash.endsWith('/wiki/' + encodeURIComponent('playbooks/build-and-review'))`, 10_000);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "playbooks/build-and-review" }).page.version, 1);
    await app.until(`(${sectionRows("playbooks")}).includes('Build and review')`);
    assert.ok(!(await app.run(topRows)).includes("Build and review"));

    step("nothing on the wiki names an id or a command");
    assert.equal(await app.run(leaks(".main.wk")), "");

    step("a phone: the sections' headings and rows as tall as a finger, nothing wider than the screen");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`!!document.querySelector('.wk.wk-ph') && !!${section("playbooks")} && !document.querySelector('.wk .wk-pane')`);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true);
    assert.ok((await app.run(`${section("playbooks")}.querySelector('a.wk-shl').getBoundingClientRect().height`)) >= 44);
    // A section's chevron is a finger's size; the heading's link has none of its own.
    assert.deepEqual(await app.run(`(() => { const b = ${secChev("playbooks")}.getBoundingClientRect(); return [b.width >= 44, b.height >= 44]; })()`), [true, true]);
    assert.equal(await app.run(`${section("playbooks")}.querySelectorAll('a.wk-shl .wk-chv').length`), 0);
    // Nested sub-wikis open no place in place on a phone: a row of its own that pushes its screen.
    const subRow = `${section("playbooks")}.querySelector('a.wk-row.wk-prow')`;
    assert.equal(await app.run(`${subRow}?.querySelector('.wk-rn')?.textContent`), "Release");
    assert.equal(await app.run(`${subRow}.querySelector('.wk-rs')?.textContent`), "1 doc");
    assert.ok((await app.run(`${subRow}.getBoundingClientRect().height`)) >= 44);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-nav .wk-list .wk-nc').length`), 0, "no nested chevron to open in place");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ Wiki 7: the tree, sub-wikis, the trail and moves

/** A page written whole by the hub, at v1. */
function seedPage(hub, project, slug, title, body = "Words.", summary = `${title}, for the test`) {
  const w = hubCmd(hub, "wiki.write", { project, slug, title, summary, body, expected_version: 0, change_summary: "New page" });
  assert.equal(w.ok, true, q(w));
}
const enc = (s) => encodeURIComponent(s);
/** The live page at a slug, or null when there is none. */
const pageAt = (hub, project, slug) => {
  try {
    return hubRead(hub, "wiki.read", { project, slug })?.page ?? null;
  } catch {
    return null;
  }
};
/** The trail above the open page or sub-wiki: its links' names (the folded "…" is a menu button, not a link). */
const trail = `[...document.querySelectorAll('.wk .wk-doc .wk-trail a.wk-tl')].map(e => e.textContent.trim())`;
/** The toast's words, while one is up. */
const toastSaid = `document.querySelector('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-t')?.textContent ?? ''`;

test("the wiki's tree: six parts deep, opened and closed as kept, sub-wiki screens, the trail, and pages and sub-wikis moved", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const DEEP = "a1/b2/c3/d4/e5/leaf";
    seedPage(app.hub, project, "app.example/spec/hosting", "Hosting", "Where it runs.");
    seedPage(app.hub, project, "app.example/spec/index", "Spec overview", "The spec, in brief. Start at [[app.example/spec/hosting]].");
    seedPage(app.hub, project, DEEP, "Leaf", "Six parts deep.");
    seedPage(app.hub, project, "a1/b2/c3/d4/e5/sibling", "Sibling", "Beside the leaf.");
    seedPage(app.hub, project, "marketing/brand/palette", "Palette", "The colours.");
    seedPage(app.hub, project, "notes", "Notes", "See [[app.example/spec/hosting]] and [[marketing/brand/palette]].");
    assert.equal(hubCmd(app.hub, "wiki.flag_stale", { project, slug: "a1/b2/c3/d4/e5/sibling", reason: "Out of date" }).ok, true);
    assert.equal(hubCmd(app.hub, "wiki.pin", { project, slug: "marketing/brand/palette", pinned: true }).ok, true);

    /** A top-level sub-wiki's section, and a nested one's row, in the list, by path. */
    const section = (path) => `document.querySelector('.wk .wk-nav .wk-sec:has(> .wk-shr > .wk-sh a.wk-shl[href$=${q(enc(path + "/"))}])')`;
    const nest = (path) => `[...document.querySelectorAll('.wk .wk-nav .wk-nest')].find(n => n.querySelector(':scope > .wk-nr > a.wk-nn')?.getAttribute('href')?.endsWith(${q(enc(path + "/"))}))`;
    const chev = (path) => `${nest(path)}.querySelector(':scope > .wk-nr > .wk-nc')`;
    const isOpen = (path) => `${chev(path)}?.getAttribute('aria-expanded') === 'true'`;
    const secChev = (path) => `${section(path)}.querySelector(':scope > .wk-shr > button.wk-nc')`;

    step("addresses: deep, dot-bearing pages and sub-wiki screens round-trip; old bookmarks read as before");
    const round = await app.run(`(() => { const r = __pillRoute; const out = []; for (const h of [
      '#/p/P/wiki/' + encodeURIComponent('a.b/c.d/e.f'), '#/p/P/wiki/' + encodeURIComponent('a.b/c.d/'), '#/p/P/wiki/' + encodeURIComponent('/'),
      '#/p/P/wiki/playbooks%2Fdeploy', '#/p/P/wiki/rules', '#/p/P/wiki']) { const p = r.parseHash(h); out.push([p.screen, r.hashOf(p) === h]); } return out; })()`);
    assert.deepEqual(round, [
      [{ kind: "wiki", slug: "a.b/c.d/e.f" }, true],
      [{ kind: "wiki", folder: "a.b/c.d" }, true],
      [{ kind: "wiki", folder: "" }, true],
      [{ kind: "wiki", slug: "playbooks/deploy" }, true],
      [{ kind: "wiki", slug: "rules" }, true],
      [{ kind: "wiki" }, true],
    ]);

    step("the list: a section a top-level sub-wiki, Playbooks first; nested sub-wikis named from their slugs, closed");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`!!${section("a1")} && !!${section("app.example")} && !!${section("marketing")}`, 15_000);
    assert.deepEqual(await app.run(text(".wk .wk-nav .wk-sec > .wk-shr .wk-nt")), ["Playbooks", "A1", "app.example", "Marketing"]);
    // Beside a top-level doc every section starts closed: nothing nested is drawn until one is opened.
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.wk .wk-nav .wk-sec > .wk-shr > .wk-nc')].map(b => b.getAttribute('aria-expanded'))`), ["false", "false", "false", "false"]);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-nav .wk-nest, .wk .wk-nav .wk-sec .wk-row').length`), 0);
    for (const p of ["a1", "app.example", "marketing"]) await app.run(`${secChev(p)}.click()`);
    await app.until(`!!${nest("a1/b2")} && !!${nest("app.example/spec")} && !!${nest("marketing/brand")}`);
    assert.equal(await app.run(`${section("a1")}.contains(${nest("a1/b2")})`), true);
    assert.equal(await app.run(`${nest("a1/b2")}.querySelector('.wk-nn .wk-nt').textContent`), "B2");
    assert.equal(await app.run(`${nest("app.example/spec")}.querySelector('.wk-nn .wk-nt').textContent`), "Spec", "a dotted name as written, its parts in words");
    // No count, no folder icon and no guide lines (UNIFIED_SPEC 7.9, Nested sub-wiki).
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-nav .wk-nest .wk-fc, .wk .wk-nav .wk-sec .wk-fc').length`), 0);
    assert.deepEqual(await app.run(`[${isOpen("a1/b2")}, ${isOpen("app.example/spec")}, ${isOpen("marketing/brand")}]`), [false, false, false], "nested sub-wikis start closed");
    assert.equal(await app.run(`${chev("a1/b2")}.getAttribute('aria-label')`), "Open B2");
    // The overview page is no row, anywhere.
    assert.equal(await app.run(`[...document.querySelectorAll('.wk .wk-nav .wk-row .wk-rn')].some(e => e.textContent === 'Spec overview')`), false);

    step("what the member opens is kept on the device; a deep page opened by its address opens the sub-wikis above it");
    await app.run(`${chev("marketing/brand")}.click()`);
    await app.until(`${isOpen("marketing/brand")} && [...${nest("marketing/brand")}.querySelectorAll('.wk-row .wk-rn')].map(e => e.textContent).join() === 'Palette'`);
    await app.run(`location.hash = '#/p/' + encodeURIComponent(${q(project)}) + '/wiki/' + encodeURIComponent(${q(DEEP)}); location.reload(); true`);
    await app.until(`${docTitle} === 'Leaf'`, 30_000);
    await app.until(`!!${nest("marketing/brand")} && ${isOpen("marketing/brand")}`, 15_000);
    for (const p of ["a1/b2", "a1/b2/c3", "a1/b2/c3/d4", "a1/b2/c3/d4/e5"]) assert.equal(await app.run(isOpen(p)), true, `${p} opened for the page`);
    assert.equal(await app.run(`${nest("a1/b2/c3/d4/e5")}.querySelector('.wk-row[aria-current=page] .wk-rn')?.textContent`), "Leaf");
    // The name steps in 12px a level and stops after four (B9), from a section's rows' 12px base.
    assert.deepEqual(await app.run(`["a1/b2", "a1/b2/c3", "a1/b2/c3/d4", "a1/b2/c3/d4/e5"].map(p => [...document.querySelectorAll('.wk .wk-nav .wk-nest')].find(n => n.querySelector(':scope > .wk-nr > a.wk-nn')?.getAttribute('href')?.endsWith(encodeURIComponent(p + '/'))).querySelector(':scope > .wk-nr').style.getPropertyValue('--wk-step'))`), ["0", "1", "2", "3"]);
    // Closed by the member while it holds the page on show: closed it stays, its name in the name weight.
    await app.run(`${chev("a1/b2")}.click()`);
    await app.until(`${chev("a1/b2")}?.getAttribute('aria-expanded') === 'false'`).catch(async (e) => {
      throw new Error(`${e.message}\nthe row: ${await app.run(`${nest("a1/b2")}?.outerHTML.slice(0, 600)`)}\nkept: ${await app.run(`JSON.stringify(Object.fromEntries(Object.entries(localStorage).filter(([k]) => k.startsWith('pill.wiki'))))`)}`);
    });
    assert.equal(await app.run(`${nest("a1/b2")}.querySelector(':scope > .wk-nr').hasAttribute('data-holds')`), true, "a closed sub-wiki holding the page on show is marked");

    step("the trail above a deep page: the first sub-wiki, the middle folded into a menu past four parts, the last two");
    assert.deepEqual(await app.run(trail), ["A1", "D4", "E5"]);
    assert.equal(await app.run(`document.querySelector('.wk .wk-doc .wk-trail .wk-tf')?.getAttribute('aria-label')`), "2 more sub-wikis");
    await app.run(clickText(".wk .wk-doc .wk-trail a.wk-tl", "D4"));
    await app.until(`${ovTitle} === 'D4' && location.hash.endsWith('/wiki/' + ${q(enc("a1/b2/c3/d4/"))})`);
    await app.until(`document.activeElement?.id === 'wk-ovt'`);
    // Its screen: Sub-wikis as rows, each with what it holds; its row marked in the list.
    assert.deepEqual(await app.run(text(".wk .wk-ov .wk-ovs .wk-sr .wk-srn")), ["E5"]);
    assert.equal(await app.run(`document.querySelector('.wk .wk-ov .wk-ovs .wk-sr .wk-srs').textContent`), "2 docs");
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-bc')?.textContent.trim()`), "2 docs, 1 sub-wiki");
    assert.equal(await app.run(`${nest("a1/b2/c3/d4")}.querySelector(':scope > .wk-nr').hasAttribute('data-current')`), true, "its row marked in the list");
    assert.deepEqual(await app.run(trail), ["A1", "B2", "C3"]);

    step("back and forward: a sub-wiki's and a page's addresses each open what they say");
    await app.run(`location.hash = '#/p/' + encodeURIComponent(${q(project)}) + '/wiki/' + encodeURIComponent('app.example/spec/'); true`);
    await app.until(`${ovTitle} === 'Spec'`);
    await app.run(`location.hash = '#/p/' + encodeURIComponent(${q(project)}) + '/wiki/' + encodeURIComponent(${q(DEEP)}); true`);
    await app.until(`${docTitle} === 'Leaf'`);
    await app.run(`history.back(); true`);
    await app.until(`${ovTitle} === 'Spec'`);
    await app.run(`history.forward(); true`);
    await app.until(`${docTitle} === 'Leaf'`);

    step("a sub-wiki's overview: its summary and words on its screen, not listed again, its pages, New doc here");
    await app.run(`${nest("app.example/spec")}.querySelector('a.wk-nn').click()`);
    await app.until(`${ovTitle} === 'Spec' && (document.querySelector('.wk .wk-ov .wk-ovi .wk-md')?.textContent ?? '').includes('The spec, in brief')`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-ov > .wk-sum')?.textContent`), "Spec overview, for the test");
    assert.deepEqual(await app.run(text(".wk .wk-ov .wk-ovs .wk-sr .wk-srn")), ["Hosting"]);
    // A count leaves the overview page out.
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-bc')?.textContent.trim()`), "1 doc");
    const specMore = await more(app);
    assert.ok(["Move folder", "Edit the overview", "History of the overview", "New doc here"].every((l) => specMore.some((i) => i.label === l)), q(specMore));
    await more(app, "New doc here");
    await app.until(`document.querySelector('.wk .wk-ed h2')?.textContent === 'New doc'`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed .wk-sp')?.textContent.trim()`), "app.example/spec/");
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Api v2"));
    assert.equal(await app.run(`document.querySelector('.wk .wk-ed input[name=slug]').value`), "api-v2");
    await app.run(typeInto(".wk .wk-ed input[name=summary]", "The second API"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`${docTitle} === 'Api v2' && location.hash.endsWith('/wiki/' + ${q(enc("app.example/spec/api-v2"))})`, 10_000);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "app.example/spec/api-v2" }).page.version, 1);

    step("the wiki's top by its address: All docs, its sub-wikis, nothing to move");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", folder: "" } })`);
    await app.until(`${ovTitle} === 'All docs' && location.hash.endsWith('/wiki/%2F')`);
    assert.ok((await app.run(text(".wk .wk-ov .wk-ovs .wk-sr .wk-srn"))).includes("app.example"));
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-bar .wk-more').length`), 0, "the top never moves");

    step("a page moved into a new sub-wiki: the picker's places, its checks, opened at its new place, the links to it updated");
    const PLACES = `[...document.querySelectorAll('.wkm .wkm-pl:has(input.wkm-r)')].map(l => [l.querySelector('.wkm-pn').textContent, l.querySelector('.wkm-ps')?.textContent ?? '', l.hasAttribute('data-chosen')])`;
    const LINE = `document.querySelector('.wkm .wkm-line')?.textContent.trim()`;
    const GO = `document.querySelector('.wkm .wkm-go')`;
    const beforePage = await app.run(`location.hash`);
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "app.example/spec/hosting" } })`);
    await app.until(`${docTitle} === 'Hosting'`);
    const pageDepth = await app.run(`history.length`);
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    assert.equal(await app.run(`document.querySelector('.u-sheet.wkm .u-sheet-h')?.textContent.trim()`), "Move to");
    assert.equal(await app.run(`document.querySelector('.u-sheet.wkm').getAttribute('aria-label')`), "Move Hosting to");
    const places = await app.run(PLACES);
    assert.deepEqual(places[0], ["Top of the wiki", "", false]);
    assert.deepEqual(places.find((p) => p[0] === "Spec"), ["Spec", "Here now", true], q(places));
    assert.ok(places.some((p) => p[0] === "E5"), "every sub-wiki is a place");
    assert.equal(await app.run(`document.querySelector('.wkm input[name=name]').value`), "hosting");
    // Left alone, nothing would change: Move is off and says nothing.
    assert.equal(await app.run(`${GO}.getAttribute('aria-disabled')`), "true");
    await app.run(typeInto(".wkm input[name=name]", "index"));
    await app.until(`${LINE} === 'This place already has a doc with this address. Move that one first, or pick another place.' && ${GO}.getAttribute('aria-disabled') === 'true'`);
    await app.run(typeInto(".wkm input[name=name]", "Bad Name"));
    assert.equal(await app.run(`document.querySelector('.wkm input[name=name]').value`), "bad name", "typed lowercase");
    await app.until(`document.querySelector('.wkm input[name=name]').getAttribute('aria-invalid') === 'true'`);
    await app.run(typeInto(".wkm input[name=name]", "hosting"));
    // A new place, inside app.example: added in the picker, made only when the page moves in.
    await app.run(`document.querySelector('.wkm input.wkm-r[value="app.example"]').click()`);
    await app.run(click(".wkm .wkm-new"));
    await app.until(`document.activeElement === document.querySelector('.wkm input[name=sub]')`);
    assert.equal(await app.run(`document.querySelector('.wkm .wkm-goes').textContent.trim()`), "It goes in app.example.");
    await app.run(typeInto(".wkm input[name=sub]", "Ops"));
    await app.run(`document.querySelector('.wkm input[name=sub]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); true`);
    await app.until(`${LINE} === 'Ops is made when the doc moves in.' && document.querySelector('.wkm .wkm-pl[data-chosen] input.wkm-r')?.value === 'app.example/ops'`);
    assert.equal(pageAt(app.hub, project, "app.example/ops/hosting"), null, "nothing stored before the move");
    await app.run(`${GO}.click()`);
    await app.until(`!document.querySelector('.wkm') && ${docTitle} === 'Hosting' && location.hash.endsWith('/wiki/' + ${q(enc("app.example/ops/hosting"))})`, 10_000);
    await app.until(`${toastSaid} === 'Moved to Ops'`);
    assert.equal(pageAt(app.hub, project, "app.example/spec/hosting"), null, "nothing left at the old slug");
    assert.equal(pageAt(app.hub, project, "app.example/ops/hosting")?.title, "Hosting");
    assert.match(hubRead(app.hub, "wiki.read", { project, slug: "notes" }).page.body, /\[\[app\.example\/ops\/hosting\]\]/);
    await app.until(`(${trail}).join() === 'app.example,Ops'`);
    // The focus on what the move opened, never left on the page's body.
    await app.until(`document.activeElement?.id === 'wk-dt'`);
    step("the moved page's entry written over: Back goes to the screen before it, never the old slug");
    assert.equal(await app.run(`history.length`), pageDepth, "no entry for the new slug of its own");
    await app.run(`history.back()`);
    await app.until(`location.hash === ${q(beforePage)}`);
    await app.run(`history.forward()`);
    await app.until(`location.hash.endsWith('/wiki/' + ${q(enc("app.example/ops/hosting"))}) && ${docTitle} === 'Hosting'`);

    step("a pinned page whose move must be approved first: Moving while it goes, Cancel live, then Sent to Needs You");
    const ASK = "ask_01J8ZZZZZZZZZZZZZZZZZZZZZZ";
    // Its answer held until let go, so what the picker does while a move is on its way is seen.
    await app.run(`(() => { const s = __pill.the(); if (!s.__real) s.__real = s.send.bind(s); window.__moves = 0; s.send = (name, args, opts) => name === 'wiki.move' ? (window.__moves++, { answer: new Promise((r) => { window.__moveGo = (a) => r(a ?? { id: 'x', ok: true, rev: 1, output: { kind: 'raised', ask: { id: ${q(ASK)} } } }); }) }) : s.__real(name, args, opts); return true; })()`);
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "marketing/brand/palette" } })`);
    await app.until(`${docTitle} === 'Palette'`);
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input.wkm-r[value="marketing"]')`);
    await app.run(`document.querySelector('.wkm input.wkm-r[value="marketing"]').click()`);
    await app.until(`${GO}.getAttribute('aria-disabled') === null`);
    await app.run(`${GO}.click()`);
    await app.until(`document.querySelector('.wkm .wkm-f')?.getAttribute('aria-busy') === 'true'`);
    // Move reads Moving and is held; Cancel and Close stay live (Wiki 7).
    assert.deepEqual(await app.run(`[${GO}.textContent.trim(), ${GO}.getAttribute('aria-disabled'), document.querySelector('.wkm .wkm-cancel').disabled, document.querySelector('.wkm .wkm-cancel').getAttribute('aria-disabled'), document.querySelector('.u-sheet.wkm .u-sheet-x').disabled]`), ["Moving", "true", false, null, false]);
    await app.run(`${GO}.click(); true`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`window.__moves`), 1, "a second press sends nothing");
    await app.run(`window.__moveGo(); true`);
    await app.until(`document.querySelector('.wkm .wkm-st')?.textContent.trim() === 'Sent to Inbox'`);
    // The form's buttons gone, the focus goes to what it says now.
    await app.until(`document.activeElement === document.querySelector('.wkm .wkm-st')`);
    assert.equal(await app.run(`location.hash.endsWith('/wiki/' + ${q(enc("marketing/brand/palette"))})`), true, "not moved yet");
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "marketing/brand/palette" }).page.title, "Palette");
    assert.equal(await app.run(leaks(".wkm")), "");
    await app.run(click(".wkm .wkm-open"));
    await app.until(`!document.querySelector('.wkm') && location.hash.includes('/inbox/' + ${q(ASK)})`);

    step("a move left on its way: Cancel closes the picker at once, and its answer comes as a toast that opens nothing");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "notes" } })`);
    await app.until(`${docTitle} === 'Notes'`);
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    await app.run(typeInto(".wkm input[name=name]", "notes-late"));
    await app.run(`${GO}.click()`);
    await app.until(`document.querySelector('.wkm .wkm-f')?.getAttribute('aria-busy') === 'true' && window.__moves === 2`);
    await app.run(click(".wkm .wkm-cancel"));
    await app.until(`!document.querySelector('.wkm')`);
    await app.run(`window.__moveGo({ id: 'x', ok: false, reason: 'the page is busy' }); true`);
    await app.until(`${toastSaid} === 'The doc did not move'`);
    assert.equal(await app.run(`location.hash.endsWith('/wiki/' + ${q(enc("notes"))}) && !document.querySelector('.wkm')`), true);

    step("the line down: a move is refused at once in the picker's line, never left waiting to be sent; Cancel closes");
    // The line said down (or back) to the screens, whatever the engine says meanwhile: every status they hear goes
    // through `__lineDown`.
    const lineDown = (down) =>
      `(() => { const p = __pill.the(); if (!p.__lineWrap) { const ls = [...p.statusListeners]; p.statusListeners.clear(); for (const fn of ls) p.statusListeners.add((s) => fn(window.__lineDown ? { ...s, line: 'offline' } : s)); p.__lineWrap = true; } window.__lineDown = ${down}; for (const fn of p.statusListeners) fn(p.status); return true; })()`;
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    await app.run(typeInto(".wkm input[name=name]", "notes-offline"));
    await app.run(lineDown(true));
    await app.run(`${GO}.click()`);
    await app.until(`${LINE} === 'The doc did not move. Check the connection and try again.'`);
    assert.equal(await app.run(`window.__moves`), 2, "nothing sent");
    assert.equal(await app.run(`document.querySelector('.wkm .wkm-f').getAttribute('aria-busy')`), null);
    await app.run(click(".wkm .wkm-cancel"));
    await app.until(`!document.querySelector('.wkm')`);
    // Offline, More's actions are off (UNIFIED_SPEC 7.9, Offline).
    assert.equal((await more(app)).find((i) => i.label === "Move to")?.off, true);

    step("the line back: a move refused by the hub says why in the picker and lets it go");
    await app.run(lineDown(false));
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    await app.run(typeInto(".wkm input[name=name]", "notes-held"));
    await app.run(`${GO}.click()`);
    await app.until(`document.querySelector('.wkm .wkm-f')?.getAttribute('aria-busy') === 'true' && window.__moves === 3`);
    await app.run(`window.__moveGo({ id: 'x', ok: false, reason: 'the page is busy' }); true`);
    await app.until(`!!${LINE} && document.querySelector('.wkm .wkm-f')?.getAttribute('aria-busy') === null && ${GO}.textContent.trim() === 'Move'`);
    await app.until(`document.activeElement === ${GO}`);
    await app.run(click(".wkm .wkm-cancel"));
    await app.until(`!document.querySelector('.wkm')`);
    assert.equal(await app.run(`location.hash.endsWith('/wiki/' + ${q(enc("notes"))})`), true);
    await app.run(`(() => { const s = __pill.the(); s.send = s.__real; return true; })()`);
    assert.equal(pageAt(app.hub, project, "notes")?.title, "Notes", "never moved");

    step("the member's own move of a pinned page is made at once, as the record makes it");
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "marketing/brand/palette" } })`);
    await app.until(`${docTitle} === 'Palette'`);
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input.wkm-r[value="marketing"]')`);
    await app.run(`document.querySelector('.wkm input.wkm-r[value="marketing"]').click()`);
    await app.until(`${GO}.getAttribute('aria-disabled') === null`);
    await app.run(`${GO}.click()`);
    await app.until(`location.hash.endsWith('/wiki/' + ${q(enc("marketing/palette"))}) && ${docTitle} === 'Palette'`, 10_000);
    await app.until(`${toastSaid} === 'Moved to Marketing'`);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "marketing/palette" }).page.pinned, true);

    step("a whole sub-wiki moved from its screen: every page under it, its screen opened at its new place");
    const beforeFolder = await app.run(`location.hash`);
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", folder: "a1" } })`);
    await app.until(`${ovTitle} === 'A1'`);
    const folderDepth = await app.run(`history.length`);
    await more(app, "Move folder");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    assert.equal(await app.run(`document.querySelector('.u-sheet.wkm .u-sheet-h')?.textContent.trim()`), "Move 2 docs to");
    assert.equal(await app.run(`[...document.querySelectorAll('.wkm input.wkm-r')].some(r => r.value === 'a1' || r.value.startsWith('a1/'))`), false, "never into itself");
    assert.deepEqual((await app.run(PLACES))[0], ["Top of the wiki", "Here now", true]);
    await app.run(typeInto(".wkm input[name=name]", "z9"));
    await app.until(`${GO}.getAttribute('aria-disabled') === null`);
    await app.run(`${GO}.click()`);
    await app.until(`${ovTitle} === 'Z9' && location.hash.endsWith('/wiki/' + ${q(enc("z9/"))})`, 10_000);
    await app.until(`document.activeElement?.id === 'wk-ovt'`);
    await app.until(`${toastSaid} === 'Moved to the top of the wiki'`);
    assert.equal(hubRead(app.hub, "wiki.read", { project, slug: "z9/b2/c3/d4/e5/leaf" }).page.title, "Leaf");
    await app.until(`!!${section("z9")} && !${section("a1")}`);
    assert.equal(await app.run(leaks(".main.wk")), "");
    step("the moved sub-wiki's entry written over: Back goes to the screen before it, never the old one's empty screen");
    assert.equal(await app.run(`history.length`), folderDepth, "no entry for the new sub-wiki of its own");
    await app.run(`history.back()`);
    await app.until(`location.hash === ${q(beforeFolder)}`);
    await app.run(`history.forward()`);
    await app.until(`${ovTitle} === 'Z9' && location.hash.endsWith('/wiki/' + ${q(enc("z9/"))})`);

    step("Back pressed with the picker open: the picker closes with the address (K18), and nothing moves");
    const beforeMove = await app.run(`location.hash`);
    // Opened as a link is, an entry of its own.
    await app.run(`location.hash = __pillRoute.hashOf({ project: ${q(project)}, screen: { kind: "wiki", slug: "app.example/spec/api-v2" } }); true`);
    await app.until(`${docTitle} === 'Api v2'`);
    await more(app, "Move to");
    await app.until(`!!document.querySelector('.wkm input[name=name]')`);
    await app.run(typeInto(".wkm input[name=name]", "api-v3"));
    await app.run(`history.back()`);
    await app.until(`location.hash === ${q(beforeMove)} && ${ovTitle} === 'Z9' && !document.querySelector('.wkm')`);
    assert.equal(pageAt(app.hub, project, "app.example/spec/api-v2")?.title, "Api v2", "not moved");
    assert.equal(pageAt(app.hub, project, "app.example/spec/api-v3"), null);

    step("a phone: no trail, Back says where it goes; a sub-wiki's screen with its rows as tall as a finger");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", folder: "z9/b2/c3/d4/e5" } })`);
    await app.until(`!!document.querySelector('.wk.wk-ph') && ${ovTitle} === 'E5'`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-bar .wk-pushn')?.id`), "wk-ovt", "the bar names it; the body does not again");
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true);
    const leafRow = `[...document.querySelectorAll('.wk .wk-ov .wk-sr')].find(a => a.querySelector('.wk-srn')?.textContent === 'Leaf')`;
    assert.ok((await app.run(`${leafRow}.getBoundingClientRect().height`)) >= 44);
    await app.run(`${leafRow}.click()`);
    await app.until(`${docTitle} === 'Leaf' && !document.querySelector('.wk .wk-ov')`);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-trail').length`), 0, "the phone draws no trail");
    assert.equal(await app.run(`document.querySelector('.wk .wk-back')?.getAttribute('aria-label')`), "Back to E5");
    assert.deepEqual(await app.run(`(() => { const d = [...document.querySelectorAll('.wk .wk-about dt')].find(t => t.textContent === 'Place')?.nextElementSibling; return [d?.textContent, d?.getAttribute('aria-label')]; })()`), ["Z9, …, E5", "Z9, B2, C3, D4, E5"]);
    assert.ok((await more(app)).some((i) => i.label === "Show in E5"), "More shows it in its sub-wiki");
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true);
    await app.run(click(".wk .wk-back"));
    await app.until(`${ovTitle} === 'E5' && !!document.querySelector('.wk .wk-ov')`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the editor (Spec Wiki S4)

const PNG_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const ASSET_MD = /!\[[^\]]*\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)/g;
/** A file made in the page: `kind` png (a real one-pixel picture), text, or a picture too big to keep. */
const fileJs = (name, kind = "png") =>
  kind === "png"
    ? `new File([Uint8Array.from(atob(${q(PNG_B64)}), c => c.charCodeAt(0))], ${q(name)}, { type: 'image/png' })`
    : kind === "big"
      ? `new File([new Uint8Array(9 * 1024 * 1024)], ${q(name)}, { type: 'image/png' })`
      : `new File(['just words'], ${q(name)}, { type: 'text/plain' })`;
const body = `document.querySelector('.wk .wk-ed textarea[name=body]')`;

test("the wiki's editor: Write, Split and Preview, the toolbar's blocks, and pictures dropped, pasted or picked", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`try { localStorage.removeItem('pill.wiki.editor'); } catch {} true`);
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`document.querySelectorAll('.wk .wk-row').length >= 3`, 15_000);
    await app.run(click(".wk .wk-bar .wk-new"));
    await app.until(`!!${body}`);

    step("Split by default where there is room: the words, and the page as it will read beside them");
    await app.until(`document.querySelector('.wk .wk-mdf')?.dataset.mode === 'split'`);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.wk .wk-seg .wk-sg')].map(b => [b.textContent.trim(), b.getAttribute('aria-pressed')])`), [
      ["Write", "false"],
      ["Split", "true"],
      ["Preview", "false"],
    ]);
    const cols = await app.run(`(() => { const t = ${body}.getBoundingClientRect(); const p = document.querySelector('.wk .wk-pv').getBoundingClientRect(); return [t.right <= p.left, Math.abs(t.top - p.top) < 2]; })()`);
    assert.deepEqual(cols, [true, true], "side by side");
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Brand guide"));
    await app.run(typeInto(".wk .wk-ed input[name=summary]", "How things look"));
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "## Colours\n\nSee [[rules]] first.\n"));
    await app.until(`document.querySelector('.wk .wk-pv .wk-md h2')?.textContent === 'Colours' && !!document.querySelector('.wk .wk-pv a.wk-lnk')`);
    // A link in the preview is never followed: the draft would be left.
    const before = await app.run(`location.hash`);
    await app.run(`document.querySelector('.wk .wk-pv a.wk-lnk').click(); true`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`location.hash`), before);
    assert.equal(await app.run(`!!${body}`), true);

    step("Preview alone, Write alone, and back");
    await app.run(clickText(".wk .wk-seg .wk-sg", "Preview"));
    await app.until(`!${body} && document.querySelector('.wk .wk-pv .wk-md h2')?.textContent === 'Colours'`);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-tbs').length`), 0, "nothing to put in while reading");
    await app.run(clickText(".wk .wk-seg .wk-sg", "Write"));
    await app.until(`!!${body} && !document.querySelector('.wk .wk-pv')`);
    assert.equal(await app.run(`${body}.value`), "## Colours\n\nSee [[rules]] first.\n", "the words kept");
    await app.run(clickText(".wk .wk-seg .wk-sg", "Split"));
    await app.until(`!!${body} && !!document.querySelector('.wk .wk-pv .wk-md')`);

    step("the toolbar: a link with its slug to type over, a callout, a palette, each drawn as it reads");
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.run(click(".wk .wk-tb[data-insert=link]"));
    assert.equal(await app.run(`(() => { const t = ${body}; return t.value.slice(t.selectionStart, t.selectionEnd); })()`), "doc");
    assert.match(await app.run(`${body}.value`), /first\.\n\[\[doc\]\]$/);
    await app.run(`(() => { const t = ${body}; t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.run(click(".wk .wk-tb[data-insert=callout]"));
    assert.equal(await app.run(`(() => { const t = ${body}; return t.value.slice(t.selectionStart, t.selectionEnd); })()`), "Something worth knowing");
    await app.run(`(() => { const t = ${body}; t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.run(click(".wk .wk-tb[data-insert=palette]"));
    await app.until(`!!document.querySelector('.wk .wk-pv .wk-co') && document.querySelectorAll('.wk .wk-pv .wk-sw').length === 2`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-pv .wk-co .wk-cot').textContent.trim()`), "Note");
    // Undo takes a block back, as it would typing.
    const withPalette = await app.run(`${body}.value`);
    await app.run(`(() => { ${body}.focus(); return document.execCommand('undo'); })()`);
    assert.ok((await app.run(`${body}.value`)).length < withPalette.length, "undone");
    await app.run(`(() => { ${body}.focus(); return document.execCommand('redo'); })()`);
    assert.equal(await app.run(`${body}.value`), withPalette);

    step("a picture pasted: said while it uploads, then its Markdown where the caret was, drawn beside it");
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(0, 0); return true; })()`);
    await app.run(`(() => { const dt = new DataTransfer(); dt.items.add(${fileJs("image.png")}); ${body}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`(${body}.value.match(${ASSET_MD}) ?? []).length === 1`, 20_000);
    const pasted = await app.run(`${body}.value`);
    assert.match(pasted, /^!\[pasted \d+\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n/, "at the caret, on its own line");
    assert.doesNotMatch(pasted, /Uploading/);
    await app.until(`!!document.querySelector('.wk .wk-pv .limg-i') && document.querySelector('.wk .wk-pv .limg-i').getAttribute('src').startsWith('blob:')`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-up').length`), 0, "nothing left to say");

    step("a picture dropped, and one picked; then a gallery of the page's own pictures");
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); const dt = new DataTransfer(); dt.items.add(${fileJs("release-flow.png")}); t.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true })); t.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`/!\\[release flow\\]\\(pill-wiki-asset:\\/\\/was_/.test(${body}.value)`, 20_000);
    assert.equal(await app.run(`document.querySelector('.wk .wk-mdf').hasAttribute('data-drop')`), false);
    await app.run(`(() => { const i = document.querySelector('.wk .wk-mdf input[type=file]'); const dt = new DataTransfer(); dt.items.add(${fileJs("picked.png")}); i.files = dt.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`/!\\[picked\\]\\(pill-wiki-asset:\\/\\/was_/.test(${body}.value)`, 20_000);
    assert.equal(await app.run(`document.querySelector('.wk .wk-mdf input[type=file]').accept`), "image/png,image/jpeg,image/webp,image/gif,image/avif,image/svg+xml,.png,.jpg,.jpeg,.webp,.gif,.avif,.svg");
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.run(click(".wk .wk-tb[data-insert=gallery]"));
    assert.match(await app.run(`${body}.value`), /```gallery\ncolumns: 2\npill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26} \| Caption 1 \| do\n```/);
    await app.until(`!!document.querySelector('.wk .wk-pv .wk-gals[data-cols="2"] .wk-gf')`);

    step("a picture dropped on the preview beside the words, or on the editor's bar, goes up too: never opened in the tab");
    for (const [at, name, alt] of [[".wk .wk-pv", "beside.png", "beside"], [".wk .wk-mdbar", "on-bar.png", "on bar"]]) {
      const kept = await app.run(
        `(() => { const el = document.querySelector(${q(at)}); const dt = new DataTransfer(); dt.items.add(${fileJs(name)}); const over = el.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true })); const dropped = el.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return [over, dropped]; })()`,
      );
      assert.deepEqual(kept, [false, false], `${at}: the browser's own drop cancelled`);
      await app.until(`${body}.value.includes('![${alt}](pill-wiki-asset://was_')`, 20_000);
      assert.equal(await app.run(`document.querySelector('.wk .wk-mdf').hasAttribute('data-drop')`), false);
    }

    step("a file dropped on the title (or anywhere else on the form) is never opened in the tab, and nothing is sent");
    const formBody = await app.run(`${body}.value`);
    const formAssets = JSON.stringify(hubRead(app.hub, "wiki.asset_list", { project })).match(/was_[0-9A-HJKMNP-TV-Z]{26}/g)?.length ?? 0;
    for (const at of [".wk .wk-ed input[name=title]", ".wk .wk-ed input[name=summary]", ".wk .wk-ed .wk-edt"]) {
      const kept = await app.run(
        `(() => { const el = document.querySelector(${q(at)}); const dt = new DataTransfer(); dt.items.add(${fileJs("stray.png")}); const over = el.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true })); const dropped = el.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return [over, dropped]; })()`,
      );
      assert.deepEqual(kept, [false, false], `${at}: the browser's own drop cancelled`);
    }
    // Words dragged onto the title are the browser's to drop, as ever.
    const words = await app.run(
      `(() => { const el = document.querySelector('.wk .wk-ed input[name=title]'); const dt = new DataTransfer(); dt.setData('text/plain', 'dragged'); return [el.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true })), el.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }))]; })()`,
    );
    assert.deepEqual(words, [true, true], "a drag of words is left alone");
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await app.run(`${body}.value`), formBody, "nothing put in the body");
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-up').length`), 0, "nothing uploading or refused");
    assert.equal(JSON.stringify(hubRead(app.hub, "wiki.asset_list", { project })).match(/was_[0-9A-HJKMNP-TV-Z]{26}/g)?.length ?? 0, formAssets, "nothing sent");

    step("Preview alone: two pictures dropped at once each keep their own line, in order, and both land in order");
    const sentBefore = (await app.run(`${body}.value`)).match(ASSET_MD)?.length ?? 0;
    // The wiki's answers held, so both lines are there to read, then let go in one go.
    await app.run(
      `(() => { const s = __pill.the(); if (!s.__real) s.__real = s.send.bind(s); window.__held = []; s.send = (name, args, opts) => name === 'wiki.asset_upload' ? { answer: new Promise((r) => window.__held.push(() => s.__real(name, args, opts).answer.then(r))) } : s.__real(name, args, opts); return true; })()`,
    );
    await app.run(clickText(".wk .wk-seg .wk-sg", "Preview"));
    await app.until(`!${body} && !!document.querySelector('.wk .wk-pv .wk-md')`);
    const both = await app.run(
      `(() => { const el = document.querySelector('.wk .wk-pv'); const dt = new DataTransfer(); dt.items.add(${fileJs("first-shot.png")}); dt.items.add(${fileJs("second-shot.png")}); el.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true })); return el.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); })()`,
    );
    assert.equal(both, false, "the browser's own drop cancelled");
    await app.until(`window.__held.length === 2`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-up:not([data-failed])').length`), 2, "both said as uploading");
    await app.run(clickText(".wk .wk-seg .wk-sg", "Write"));
    await app.until(`!!${body}`);
    assert.match(
      await app.run(`${body}.value`),
      /\n\n!\[Uploading first-shot\.png…\]\(#uploading-\d+\)\n\n!\[Uploading second-shot\.png…\]\(#uploading-\d+\)\n*$/,
      "each line kept, the first before the second, at the end",
    );
    await app.run(clickText(".wk .wk-seg .wk-sg", "Preview"));
    await app.until(`!${body} && !!document.querySelector('.wk .wk-pv .wk-md')`);
    // Both answers in the same moment, the second first: neither swap writes over the other.
    await app.run(`(() => { const h = window.__held.splice(0); h.reverse().forEach((f) => f()); return true; })()`);
    await app.until(`document.querySelectorAll('.wk .wk-up').length === 0`, 20_000);
    await app.run(`(() => { const s = __pill.the(); s.send = s.__real; return true; })()`);
    await app.run(clickText(".wk .wk-seg .wk-sg", "Split"));
    await app.until(`!!${body} && !!document.querySelector('.wk .wk-pv .wk-md')`);
    const landed = await app.run(`${body}.value`);
    assert.doesNotMatch(landed, /Uploading/);
    assert.equal(landed.match(ASSET_MD)?.length ?? 0, sentBefore + 2, "each picture once");
    assert.match(landed, /\n\n!\[first shot\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n\n!\[second shot\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n*$/, "in the order dropped");

    step("what can't go on a page is said plainly, and nothing is sent");
    const assetsBefore = JSON.stringify(hubRead(app.hub, "wiki.asset_list", { project })).match(/was_[0-9A-HJKMNP-TV-Z]{26}/g)?.length ?? 0;
    await app.run(`(() => { const t = ${body}; const dt = new DataTransfer(); dt.items.add(${fileJs("notes.txt", "text")}); t.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`[...document.querySelectorAll('.wk .wk-up[data-failed]')].some(e => e.textContent.includes('Only PNG, JPEG, WebP, GIF, AVIF or SVG pictures can go in a doc'))`);
    await app.run(`(() => { const t = ${body}; const dt = new DataTransfer(); dt.items.add(${fileJs("huge.png", "big")}); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`[...document.querySelectorAll('.wk .wk-up[data-failed]')].some(e => e.textContent.includes('That picture is too big: a picture can be up to 8 MB'))`);
    assert.equal(await app.run(`document.querySelector('.wk .wk-up[data-failed]').getAttribute('role')`), "alert");
    assert.doesNotMatch(await app.run(`${body}.value`), /Uploading/, "the line it stood on taken out");
    assert.equal(JSON.stringify(hubRead(app.hub, "wiki.asset_list", { project })).match(/was_[0-9A-HJKMNP-TV-Z]{26}/g)?.length ?? 0, assetsBefore);
    await app.run(clickText(".wk .wk-up button", "Dismiss"));
    await app.run(clickText(".wk .wk-up button", "Dismiss"));
    await app.until(`document.querySelectorAll('.wk .wk-up').length === 0`);
    assert.equal(await app.run(leaks(".main.wk")), "");

    step("saved: the page reads with its pictures, gallery, callout and palette");
    await app.run(typeInto(".wk .wk-ed input[name=slug]", "brand-guide"));
    await app.run(click(".wk .wk-ed .wk-save"));
    await app.until(`${docTitle} === 'Brand guide' && !document.querySelector('.wk .wk-ed')`, 10_000);
    await app.until(`document.querySelectorAll('.wk .wk-doc .limg-i').length >= 3 && !!document.querySelector('.wk .wk-doc .wk-co') && document.querySelectorAll('.wk .wk-doc .wk-sw').length === 2 && !!document.querySelector('.wk .wk-doc .wk-gals')`, 20_000);
    assert.equal((hubRead(app.hub, "wiki.read", { project, slug: "brand-guide" }).page.body.match(ASSET_MD) ?? []).length, 7);

    step("a phone: no room for two columns, so Write and Preview one at a time; nothing wider than the screen");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // On a phone Edit is the first item under More (Wiki 6).
    await app.until(`!!document.querySelector('.wk.wk-ph')`);
    await more(app, "Edit");
    await app.until(`!!document.querySelector('.wk .wk-mdf')`);
    await app.until(`document.querySelector('.wk .wk-mdf').dataset.mode === 'write'`);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.wk .wk-seg .wk-sg')].map(b => b.textContent.trim())`), ["Write", "Preview"]);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true);
    assert.ok((await app.run(`document.querySelector('.wk .wk-tb').getBoundingClientRect().height`)) >= 44);
    await app.run(clickText(".wk .wk-seg .wk-sg", "Preview"));
    await app.until(`!!document.querySelector('.wk .wk-pv .wk-md') && !${body}`);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true);
    // Wide again: Split is offered again.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await app.until(`[...document.querySelectorAll('.wk .wk-seg .wk-sg')].map(b => b.textContent.trim()).join() === 'Write,Split,Preview'`);
  } finally {
    await app.close();
  }
});

test("the wiki's editor: multi-MiB pictures go up in pieces then become the wiki's, a gallery's line holds its place, a deleted line's picture goes at the end", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`try { localStorage.removeItem('pill.wiki.editor'); } catch {} true`);
    await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki" } })`);
    await app.until(`document.querySelectorAll('.wk .wk-row').length >= 3`, 15_000);
    await app.run(click(".wk .wk-bar .wk-new"));
    await app.until(`!!${body}`);
    await app.run(typeInto(".wk .wk-ed input[name=title]", "Large pictures"));
    await app.run(typeInto(".wk .wk-ed textarea[name=body]", "Intro.\n\nOutro.\n"));
    // Every command the page sends, noted: its name, its fields, and how many bytes of picture it carries (a binary line
    // sends them as a Uint8Array, an older one as base64: counted as the bytes either way).
    await app.run(`(() => { const s = __pill.the(); if (!s.__real) s.__real = s.send.bind(s); window.__sent = []; window.__held = []; window.__hold = false; s.send = (name, args, opts) => { window.__sent.push({ name, keys: Object.keys(args ?? {}).sort(), data: ((d) => ArrayBuffer.isView(d) ? d.byteLength : Math.floor(String(d ?? '').length * 3 / 4))(args?.data ?? args?.data_base64), attachment: args?.attachment ?? null }); if (name === 'wiki.asset_upload' && window.__hold) return { answer: new Promise((r) => window.__held.push(() => s.__real(name, args, opts).answer.then(r))) }; return s.__real(name, args, opts); }; return true; })()`);
    /** A picture of `mib` MiB in the page: the one-pixel PNG, then bytes of its own after its end (its decoders stop there). */
    const bigPng = (name, mib, seed) =>
      `(() => { const head = Uint8Array.from(atob(${q(PNG_B64)}), c => c.charCodeAt(0)); const n = Math.round(${mib} * 1024 * 1024); const b = new Uint8Array(n); b.set(head); for (let i = head.length; i < n; i++) b[i] = (i * 31 + ${seed}) % 251; return new File([b], ${q(name)}, { type: 'image/png' }); })()`;

    step("two multi-MiB pictures dropped at once: each sent as attachment pieces, then made the wiki's by its attachment");
    await app.run(`(() => { const t = ${body}; t.focus(); const at = t.value.indexOf('Outro'); t.setSelectionRange(at, at); const dt = new DataTransfer(); dt.items.add(${bigPng("big-diagram.png", 2.75, 1)}); dt.items.add(${bigPng("bigger-diagram.png", 4.5, 2)}); t.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`(${body}.value.match(${ASSET_MD}) ?? []).length === 2`, 60_000);
    const placed = await app.run(`${body}.value`);
    assert.match(placed, /^Intro\.\n\n!\[big diagram\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n\n!\[bigger diagram\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n\nOutro\.\n$/, "each where the caret was, in order");
    assert.doesNotMatch(placed, /Uploading/);
    const sent = await app.run(`window.__sent`);
    const pieces = sent.filter((c) => c.name === "attachment.upload");
    const made = sent.filter((c) => c.name === "wiki.asset_upload");
    // 2.75 MiB whole and 4.5 MiB in two pieces on a direct line; through a relay every one is 512 KiB (the unit test).
    assert.ok(pieces.length >= 3, `${pieces.length} attachment pieces`);
    assert.ok(pieces.every((c) => c.data <= 4 * 1024 * 1024), `no piece over 4 MiB: ${pieces.map((c) => c.data)}`);
    assert.ok(pieces.some((c) => c.keys.includes("upload_id") && c.keys.includes("offset")), "the larger one in pieces");
    assert.equal(made.length, 2);
    for (const c of made) {
      assert.deepEqual(c.keys, ["alt", "attachment", "filename", "project"], "made the wiki's by its attachment");
      assert.match(c.attachment, /^att_/);
      assert.equal(c.data, 0, "no picture in it");
    }
    assert.equal(sent.some((c) => c.keys.includes("data_base64")), false, "never a picture whole in one command");
    // Kept as the wiki's, each its own; drawn beside the words.
    const ids = [...placed.matchAll(/was_[0-9A-HJKMNP-TV-Z]{26}/g)].map((m) => m[0]);
    assert.equal(new Set(ids).size, 2);
    const kept = JSON.stringify(hubRead(app.hub, "wiki.asset_list", { project }));
    for (const id of ids) assert.ok(kept.includes(id), `${id} is the wiki's`);
    await app.until(`document.querySelectorAll('.wk .wk-pv .limg-i').length === 2 && [...document.querySelectorAll('.wk .wk-pv .limg-i')].every(i => i.getAttribute('src')?.startsWith('blob:') && i.complete && i.naturalWidth === 1)`, 60_000);

    step("a gallery picked: one line for all its pictures where the caret was, the block swapped in there, the member's focus and typing left alone");
    await app.run(`(() => { ${body}.value = 'Top.\\n\\nBottom.\\n'; ${body}.dispatchEvent(new InputEvent('input', { bubbles: true })); const t = ${body}; t.focus(); t.setSelectionRange(5, 5); return true; })()`);
    await app.run(`window.__hold = true; true`);
    await app.run(click(".wk .wk-tb[data-insert=gallery]"));
    await app.run(`(() => { const i = document.querySelector('.wk .wk-mdf input[type=file]'); const dt = new DataTransfer(); dt.items.add(${bigPng("g1.png", 0.01, 3)}); dt.items.add(${bigPng("g2.png", 0.01, 4)}); i.files = dt.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`/^Top\\.\\n\\n!\\[Uploading 2 pictures…\\]\\(#uploading-\\d+\\)\\n\\nBottom/.test(${body}.value)`);
    await app.until(`window.__held.length === 2`, 20_000);
    // The member goes on in the summary while the pictures finish.
    await app.run(`(() => { const s = document.querySelector('.wk .wk-ed input[name=summary]'); s.focus(); s.value = 'Pictures'; s.dispatchEvent(new InputEvent('input', { bubbles: true })); s.setSelectionRange(3, 3); return true; })()`);
    await app.run(`window.__hold = false; window.__held.splice(0).forEach((go) => go()); true`);
    await app.until(`!/Uploading/.test(${body}.value) && /\\x60\\x60\\x60gallery/.test(${body}.value)`, 20_000);
    assert.match(await app.run(`${body}.value`), /^Top\.\n\n```gallery\ncolumns: 2\npill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26} \| Caption 1 \| do\npill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26} \| Caption 2 \| do\n```\n\nBottom\.\n$/, "in its line's place");
    assert.deepEqual(await app.run(`[document.activeElement?.name, document.activeElement?.selectionStart]`), ["summary", 3], "the focus and caret where the member left them");

    step("a picture whose line was deleted while it uploaded: at the end, the focus and caret left alone");
    await app.run(`(() => { ${body}.value = 'One.\\n\\nTwo.\\n'; ${body}.dispatchEvent(new InputEvent('input', { bubbles: true })); const t = ${body}; t.focus(); t.setSelectionRange(0, 0); return true; })()`);
    await app.run(`window.__hold = true; true`);
    await app.run(`(() => { const dt = new DataTransfer(); dt.items.add(${bigPng("late.png", 0.02, 5)}); ${body}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`/Uploading late\\.png…/.test(${body}.value)`);
    await app.until(`window.__held.length === 1`, 20_000);
    // Its line deleted, the caret put in the middle of the words.
    await app.run(`(() => { const t = ${body}; t.value = t.value.replace(/!\\[Uploading[^\\n]*\\n\\n?/, ''); t.dispatchEvent(new InputEvent('input', { bubbles: true })); t.setSelectionRange(2, 4); return true; })()`);
    assert.equal(await app.run(`${body}.value`), "One.\n\nTwo.\n");
    await app.run(`window.__hold = false; window.__held.splice(0).forEach((go) => go()); true`);
    await app.until(`/!\\[late\\]\\(pill-wiki-asset:/.test(${body}.value)`, 20_000);
    assert.match(await app.run(`${body}.value`), /^One\.\n\nTwo\.\n\n!\[late\]\(pill-wiki-asset:\/\/was_[0-9A-HJKMNP-TV-Z]{26}\)\n$/, "at the end, on a line of its own");
    assert.deepEqual(await app.run(`[document.activeElement === ${body}, ${body}.selectionStart, ${body}.selectionEnd]`), [true, 2, 4], "the selection kept");

    step("pasted cells from a spreadsheet paste as words, never as the picture of them");
    const before = await app.run(`${body}.value`);
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); const dt = new DataTransfer(); dt.items.add(${fileJs("image.png")}); dt.setData('text/plain', 'a\\tb\\n1\\t2'); dt.setData('text/html', '<table><tr><td>a</td><td>b</td></tr></table>'); const e = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }); t.dispatchEvent(e); window.__cellsPrevented = e.defaultPrevented; return true; })()`);
    assert.equal(await app.run(`window.__cellsPrevented`), false, "left to the field as words");
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`${body}.value`), before, "no picture put in");
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-up').length`), 0);
    await app.run(`(() => { const s = __pill.the(); s.send = s.__real; return true; })()`);
    assert.equal(await app.run(leaks(".main.wk")), "");
  } finally {
    await app.close();
  }
});
