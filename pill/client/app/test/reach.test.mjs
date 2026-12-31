// Who uses a resource, against a real hub, as a place's page sets it right on the page (its "Access", each row
// holding at once): a reach refused for a thread that stands on it asks first and changes nothing until its yes
// (which forces it, unbinding the thread); Cancel, or Close on a list a choice of "some" opened first, puts the choice
// back as saved. Compartments have no settings tab any more (R2), so they are not drawn here.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok) => {
  for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
/** Holds for the whole wait: what must not happen (a command sent) had its time to. */
const steady = async (ok, ms = 1_500) => {
  for (let i = 0; i < ms / 100; i++) {
    if (!ok()) return false;
    await new Promise((r) => setTimeout(r, 100));
  }
  return ok();
};
const J = JSON.stringify;
const ACCESS = `document.querySelector('.us-page section[data-sec-name="Access"]')`;
/** A row of Access by its name. */
const row = (name) => `[...${ACCESS}.querySelectorAll('.us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
/** A choice of Access, set as the member sets it: its native select changed. */
const choose = (name, value) => `(() => {
  const s = ${row(name)}.querySelector('select');
  s.value = ${J(value)};
  s.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
})()`;
/** What a choice's select holds now (the DOM's, not what Solid last set). */
const chosen = (name) => `(${row(name)}?.querySelector('select')?.value ?? '')`;
const SHEET = `document.querySelector('.u-sheet:not(.u-confirm)')`;
const CONFIRM = `document.querySelector('.u-sheet.u-confirm')`;
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const reachOf = (hub, id) => rows(hub, "place").find((p) => p.id === id).reach ?? {};
/**
 * The hub refusing the next reach changes (not the question's forced yes) as it refuses one that would take a place from
 * a thread running there (`conflict`): the page's engine answers them itself, with the hub's own words, id and all.
 * Taken back by `HUB_ANSWERS`.
 */
const REFUSED_WORDS = "mac-mini.local would leave out the thread Deploy (thr_01M9TXDHNVSGE416VZ2Z9B9VY6) through its place, running there now: let it finish or move it first";
const HUB_REFUSES = `(() => {
  const e = __pill.the();
  e.__realSend ??= e.send;
  e.send = (n, a, o) => (n === "reach.set" && !a.force ? { answer: Promise.resolve({ id: "stub", ok: false, reason: ${J(REFUSED_WORDS)}, rejected: { why: "conflict" } }) } : e.__realSend.call(e, n, a, o));
  return true;
})()`;
const HUB_ANSWERS = `(() => { const e = __pill.the(); if (e.__realSend) (e.send = e.__realSend), delete e.__realSend; return true; })()`;
/** The newest toast's words and tone. */
const TOAST = `(() => { const c = [...document.querySelectorAll('.u-toast-card')].at(-1); return c ? { tone: c.dataset.tone ?? '', text: c.textContent.trim() } : null; })()`;
/** The refusal as the screens say it: the hub's words, the thread by its title, never its id. */
const SAID = "mac-mini.local would leave out the thread Deploy through its place, running there now: let it finish or move it first";

/**
 * Opens a place added by address as the member does (UNIFIED_SPEC 7.12): Settings from the workspace button, Places
 * from the side list, the place's row under "Other machines" to its own page, where "Access" is set right on the page
 * (no "Who uses it" sheet stands in for it).
 */
async function placePage(app, name) {
  await app.run(`document.querySelector('.sft .wsb').click()`);
  const area = `[...document.querySelectorAll('.us-side .us-side-row > span:not(.us-side-n)')].find((n) => n.textContent.trim() === 'Places')?.closest('button')`;
  await app.until(`!!${area}`);
  await app.run(`${area}.click()`);
  const row = `[...document.querySelectorAll('.us-page section[data-sec-name="Other machines"] .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
  await app.until(`!!${row}`);
  await app.run(`${row}.querySelector('button.us-row').click()`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(name)}`);
  await app.until(`!!${ACCESS}?.querySelector('select')`);
  assert.equal(await app.run(`${ACCESS}.querySelectorAll('.us-sec-a').length + [...document.querySelectorAll('.us-page button')].filter((b) => /^(Edit|Who uses it)$/.test(b.textContent.trim())).length`), 0, "an Edit or Who uses it button");
}

test("a reach refused for the threads on it asks first, forced only on its yes; a choice called off goes back", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // A spare node, and a thread outside projects pinned to it.
    const spare = madeId(cmd(app.hub, "place.add", { provider: "ssh", name: "Spare box", kind: "node", where: "away", at_once: 2, when_full: { then: "queue" } }));
    assert.ok(spare, "the spare box");
    const errand = madeId(cmd(app.hub, "thread.create", { title: "Pinned errand" }));
    assert.ok(errand, "the errand");
    assert.equal(cmd(app.hub, "thread.pin_place", { thread: errand, place: spare }).ok, true);
    await placePage(app, "Spare box");

    step("a choice of some asks which first; Close puts the choice back, nothing sent");
    assert.equal(await app.run(chosen("Projects")), "all");
    await app.run(choose("Projects", "only"));
    await app.until(`${SHEET}?.querySelector('.u-sheet-h')?.textContent.includes('Which projects')`);
    // Done waits until one is named.
    assert.equal(await app.run(`${button(SHEET, "Done")}.disabled`), true);
    await app.run(`${SHEET}.querySelector('.u-sheet-x').click()`);
    await app.until(`!${SHEET} && ${chosen("Projects")} === 'all' && !${row("Which projects")}`);
    assert.ok(await steady(() => (reachOf(app.hub, spare).projects?.kind ?? "all") === "all"), J(reachOf(app.hub, spare)));
    // Drawn again, the choice has the focus back after Close too (#20397 R1 M3).
    await app.until(`document.activeElement === ${row("Projects")}?.querySelector('select')`);

    step("a change the hub refuses (not a stranded thread): a fault toast in its own words, the choice back, the focus on it");
    await app.run(HUB_REFUSES);
    await app.run(`document.activeElement?.blur(), true`);
    await app.run(choose("Personal & Home", "none"));
    const said = await app.until(`(() => { const t = ${TOAST}; return t && t.text.includes('mac-mini.local') ? t : false; })()`);
    assert.equal(said.tone, "fault", J(said));
    assert.ok(said.text.includes(SAID) && !/thr_/.test(said.text), J(said));
    await app.until(`!${CONFIRM} && ${chosen("Personal & Home")} === 'all_outside' && document.activeElement === ${row("Personal & Home")}?.querySelector('select')`);
    // A later refusal from a list (Except: no choice picked for it) never sends the focus to the choice picked before (M4).
    await app.run(`${row("Except")}.querySelector('button.us-row').click()`);
    await app.until(`!!${SHEET}?.querySelector('.us-checks [role=checkbox]')`);
    await app.run(`${SHEET}.querySelector('.us-checks [role=checkbox]').click(), true`);
    await app.run(`(document.activeElement?.blur(), ${button(SHEET, "Done")}.click(), true)`);
    await app.until(`!${SHEET}`);
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await app.run(`document.activeElement === ${row("Personal & Home")}?.querySelector('select') || document.activeElement === ${row("Projects")}?.querySelector('select')`), false, "a list's refusal took the focus to an older choice");
    assert.ok(!(reachOf(app.hub, spare).except ?? []).length, J(reachOf(app.hub, spare)));
    await app.run(HUB_ANSWERS);

    step("each change holds at once: Projects to None strands nothing (the errand is Personal & Home)");
    await app.run(choose("Projects", "none"));
    assert.ok(await settle(() => reachOf(app.hub, spare).projects?.kind === "none"), J(reachOf(app.hub, spare)));
    await app.until(`${chosen("Projects")} === 'none' && !${CONFIRM}`);

    step("Personal & Home to None would leave out the pinned errand: asked first, Cancel puts it back");
    // On the choice first, as a member who changes it is: Cancel gives the focus back to where it was.
    assert.equal(await app.run(`(() => { const s = ${row("Personal & Home")}.querySelector('select'); s.focus(); return document.activeElement === s; })()`), true, "the choice takes the focus");
    await app.run(choose("Personal & Home", "none"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('.u-sheet-h').textContent.trim()`), "Spare box is in use");
    assert.match(await app.run(`${CONFIRM}.querySelector('.u-sheet-d').textContent`), /Pinned errand uses it now and would be unbound\./);
    assert.ok(await app.run(`!!${button(CONFIRM, "Unbind Pinned errand")}`), "its yes names the thread");
    assert.ok(await steady(() => (reachOf(app.hub, spare).threads?.kind ?? "all_outside") === "all_outside"), `changed before the yes: ${J(reachOf(app.hub, spare))}`);
    await app.run(`${button(CONFIRM, "Cancel")}.click()`);
    // The select itself goes back to what is saved, not only what Solid last set.
    await app.until(`!${CONFIRM} && ${chosen("Personal & Home")} === 'all_outside'`);
    assert.equal(rows(app.hub, "thread").find((t) => t.id === errand).pinned_place, spare, "Cancel unbound it");
    // Drawn again, the choice has the focus back, never left on the page's body (#19846 M5).
    await app.until(`document.activeElement === ${row("Personal & Home")}?.querySelector('select')`);

    step("asked again and answered yes: forced, which unbinds the errand");
    await app.run(choose("Personal & Home", "none"));
    await app.until(`!!${button(CONFIRM, "Unbind Pinned errand")}`);
    await app.run(`${button(CONFIRM, "Unbind Pinned errand")}.click()`);
    assert.ok(await settle(() => reachOf(app.hub, spare).threads?.kind === "none"), J(reachOf(app.hub, spare)));
    await app.until(`!${CONFIRM} && ${chosen("Personal & Home")} === 'none'`);
    const unpinned = rows(app.hub, "thread").find((t) => t.id === errand);
    assert.equal(unpinned.pinned_place ?? null, null, J(unpinned));

    step("two choices changed at once, before either's echo: both hold, the second built on the first (#19846 M4)");
    const both = () => (reachOf(app.hub, spare).projects?.kind ?? "all") === "all" && (reachOf(app.hub, spare).threads?.kind ?? "all_outside") === "all_outside";
    assert.equal(await app.run(`(${choose("Projects", "all")}, ${choose("Personal & Home", "all_outside")})`), true);
    assert.ok(await settle(both), J(reachOf(app.hub, spare)));
    assert.ok(await steady(both, 1_000), `one undid the other: ${J(reachOf(app.hub, spare))}`);
    await app.until(`!${CONFIRM} && ${chosen("Projects")} === 'all' && ${chosen("Personal & Home")} === 'all_outside'`);
  } finally {
    await app.close();
  }
});

test("Except projects: a search over hundreds in its list, ticked and Done, saved on the hub", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const spare = madeId(cmd(app.hub, "place.add", { provider: "ssh", name: "Spare box", kind: "node", where: "away", at_once: 2, when_full: { then: "queue" } }));
    assert.ok(spare, "the spare box");
    for (let i = 1; i <= 120; i++) cmd(app.hub, "project.create", { name: `Client ${String(i).padStart(3, "0")}` });
    const target = rows(app.hub, "project").find((p) => p.name === "Client 117");
    assert.ok(target, "Client 117");

    await placePage(app, "Spare box");
    // All projects (as it starts): Except is a row of its own that opens its list.
    await app.until(`${chosen("Projects")} === 'all' && !!${row("Except")}`, 10_000);
    assert.equal(await app.run(`${row("Except")}.querySelector('.us-row-v').textContent.trim()`), "None");
    await app.run(`${row("Except")}.querySelector('button.us-row').click()`);
    const field = `${SHEET}?.querySelector('.u-search input')`;
    await app.until(`!!${field}`, 10_000);
    // Typed as a person types: the field focused, then the words in.
    await app.run(`(() => { ${field}.focus(); return document.activeElement === ${field}; })()`);
    await app.send("Input.insertText", { text: "Client 11" });
    const ticks = `[...${SHEET}.querySelectorAll('.us-checks [role=checkbox]')].filter((o) => o.getClientRects().length > 0)`;
    const shown = await app.until(`${ticks}.length > 0 && ${ticks}.length <= 11 && ${ticks}.map((o) => o.querySelector('.us-row-n').textContent.trim())`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`JSON.stringify({ value: ${field}.value, shown: ${ticks}.map((o) => o.textContent.trim()).slice(0, 15) })`)}`);
    });
    assert.ok(shown.every((t) => t.startsWith("Client 11")), `the search narrows it: ${J(shown)}`);
    const pick = `${ticks}.find((o) => o.querySelector('.us-row-n').textContent.trim() === 'Client 117')`;
    await app.run(`${pick}.click()`);
    await app.until(`${pick}?.getAttribute('aria-checked') === 'true'`);
    // Nothing is sent until Done.
    assert.ok(await steady(() => !(reachOf(app.hub, spare).except ?? []).length, 800), J(reachOf(app.hub, spare)));
    await app.run(`${button(SHEET, "Done")}.click()`);
    assert.ok(await settle(() => (reachOf(app.hub, spare).except ?? []).includes(target.id)), J(reachOf(app.hub, spare)));
    await app.until(`!${SHEET} && ${row("Except")}.querySelector('.us-row-v').textContent.trim() === 'Client 117'`, 15_000);
  } finally {
    await app.close();
  }
});

test("a channel's Access (ReachSection, on Auth's and a channel's pages): a choice holds, a refusal is a fault toast with its choice back and focused, Close puts a choice of some back", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const chan = () => rows(app.hub, "channel").find((c) => c.name === "iMessage");
    assert.ok(await settle(() => !!chan()), "the demo's iMessage channel");
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "lines", sel: "line:iMessage" } })`);
    const ACC = `document.querySelector('.lnacc')`;
    const crow = (name) => `[...(${ACC}?.querySelectorAll('.u-list > li') ?? [])].find((li) => li.querySelector('.u-row-n')?.textContent.trim() === ${J(name)})`;
    const cpick = (name, value) => `(() => { const s = ${crow(name)}.querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
    const cvalue = (name) => `(${crow(name)}?.querySelector('select')?.value ?? '')`;
    const reach = () => chan()?.reach ?? {};
    await app.until(`!!${crow("Projects")}?.querySelector('select') && !!${crow("Personal & Home")}?.querySelector('select')`, 20_000);

    step("each change holds at once: Projects to None and back");
    await app.run(cpick("Projects", "none"));
    assert.ok(await settle(() => reach().projects?.kind === "none"), J(reach()));
    await app.until(`${cvalue("Projects")} === 'none'`);
    await app.run(cpick("Projects", "all"));
    assert.ok(await settle(() => (reach().projects?.kind ?? "all") === "all"), J(reach()));
    await app.until(`${cvalue("Projects")} === 'all'`);

    step("refused: a fault toast in the hub's words (no id), the choice back to what is saved, the focus on it");
    await app.run(HUB_REFUSES);
    await app.run(`document.activeElement?.blur(), true`);
    await app.run(cpick("Personal & Home", "none"));
    const said = await app.until(`(() => { const t = ${TOAST}; return t && t.text.includes('mac-mini.local') ? t : false; })()`);
    assert.equal(said.tone, "fault", J(said));
    assert.ok(said.text.includes(SAID) && !/thr_/.test(said.text), J(said));
    await app.until(`${cvalue("Personal & Home")} === ${J(reach().threads?.kind ?? "all_outside")} && document.activeElement === ${crow("Personal & Home")}?.querySelector('select')`);
    assert.ok(await steady(() => (reach().threads?.kind ?? "all_outside") === "all_outside", 800), J(reach()));
    await app.run(HUB_ANSWERS);

    step("a choice of some opens its list first; Close puts the choice back with the focus on it, nothing sent");
    await app.run(`document.activeElement?.blur(), true`);
    await app.run(cpick("Projects", "only"));
    await app.until(`${SHEET}?.querySelector('.u-sheet-h')?.textContent.includes('Which projects')`);
    await app.run(`${SHEET}.querySelector('.u-sheet-x').click()`);
    await app.until(`!${SHEET} && ${cvalue("Projects")} === 'all' && document.activeElement === ${crow("Projects")}?.querySelector('select')`);
    assert.ok(await steady(() => (reach().projects?.kind ?? "all") === "all", 800), J(reach()));
  } finally {
    await app.close();
  }
});
