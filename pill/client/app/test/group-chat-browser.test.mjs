// A group in the Assistant, in the browser on its stand-in (`__pill.assistant.fixture()`): told apart by its icon and its
// line with its people, its title renamed in place (Enter saves, Escape and Cancel keep it), its people named and
// cleared there with Undo, and its chat telling each of them apart live: a name given shows on every message of theirs
// at once, two people with the same name are two runs, a name someone gave the line themselves is marked, and the
// owner is You. A group waiting to be let in is named as a group, never after whoever wrote first, and counted as the
// hub will keep it. The pure pieces are `group-chat.test.mjs`'s; this one needs a headless Chrome (`CHROME`) and a
// built hub.
//
// Ported to the Unified UX (Approved.tsx's `NameInPlace`, `groupLine`, `People` and `MemberName`; Requests.tsx's group
// name field). Where the redesign words or builds a thing differently on purpose, the redesign's is checked and a
// comment says so: a group is told apart by its people icon and its line ("iMessage group, 5 people", `groupLine` in
// chat/parts.ts), not a "Group, 5 people" badge (Approved.tsx:4-6, Requests.tsx:4-6); the title's pencil is "Rename"
// and its field "Name" (`NameInPlace`, parts.tsx:518-523); a person's row is one button ending in "Rename" or "Name"
// (`MemberName`), with no "Contact" or "You" tag.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FAMILY = asId("ctc", 4);
const PADEL = asId("arq", 2);
const PEOPLE_HINT = "A name here only labels them in this group. It does not let them message your assistant one to one.";

async function assistantAt(app, tab, sel, { width = 1440, height = 900, mode = "ink", opts = {} } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`__pill.assistant.fixture(${J(opts)})`);
  await go(app, tab, sel);
}
async function go(app, tab, sel) {
  await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab, ...(sel ? { sel } : {}) })} })`);
  await app.until(`!!document.querySelector('.asx .alp')${sel ? " && !!document.querySelector('.asx .adp .adh')" : ""}`, 15_000);
  await sleep(120);
}
const lastSent = (app) => app.run(`__pill.assistant.sent().at(-1)`);
const sentCount = (app) => app.run(`__pill.assistant.sent().length`);
/** Types into an input as a person does, and presses a key in it. The name fields are read on Enter, not bound. */
const typeIn = (app, sel, value) => app.run(`(() => { const i = document.querySelector(${J(sel)}); if (!i) return false; i.value = ${J(value)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
const key = (app, sel, k) => app.run(`(() => { const i = document.querySelector(${J(sel)}); if (!i) return false; i.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(k)}, bubbles: true, cancelable: true })); return true; })()`);
const click = (app, sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) return false; b.click(); return true; })()`);
/** The group's page head (Approved.tsx `Contact`: `.adh` with `NameInPlace heading`, then `.ameta`). */
const HEAD = ".asx .adp .adh";
const TITLE = `${HEAD} h2`;
const PENCIL = `${HEAD} button.arn-b`;
const FIELD = `${HEAD} input.arn-in`;
/** Settings or Chat, by the switch under the contact's facts (`.aviewh`; it sat in the header before the redesign). */
const view = async (app, which) => {
  await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${J(which)}).click()`);
  if (which === "Chat") await app.until(`document.querySelectorAll('.asx .athr .abub').length > 0`);
  else await app.until(`!!document.querySelector('.asx .adp [data-sec=access]') && !document.querySelector('.asx .athr')`);
};
/** Each run of the group's people in the chat, by the header over it: what it shows, and its hover. */
// What a header shows: its text but the words only a screen reader hears.
const SHOWN = "(b) => [...b.childNodes].filter((n) => !n.classList?.contains('sr')).map((n) => n.textContent).join('')";
const headers = (app) => app.run(`[...document.querySelectorAll('.asx .athr .atm:not(.ame) .atmh b')].map((b) => [(${SHOWN})(b), b.className, b.getAttribute('title') ?? ''])`);
/** One of the group's people on its page (`People`: `[data-sec=people] .amems > li.amem`). */
const person = (n) => `.asx .adp [data-sec=people] .amems > li:nth-child(${n})`;
/** Presses the Assistant toast's Undo. */
const undoToast = async (app) => {
  await app.until(`[...document.querySelectorAll('.u-toast-item[data-toast="assistant-status"]:not([data-leaving]) .u-toast-a')].some((b) => b.textContent.trim() === 'Undo')`);
  await app.run(`[...document.querySelectorAll('.u-toast-item[data-toast="assistant-status"]:not([data-leaving]) .u-toast-a')].find((b) => b.textContent.trim() === 'Undo').click()`);
  await app.until(`__pill.assistant.sent().at(-1)?.name === 'assistant.audit.undo'`);
};
const toastSays = (text) => `[...document.querySelectorAll('.u-toast-item[data-toast="assistant-status"]:not([data-leaving]) .u-toast-t')].some((s) => s.textContent === ${J(text)})`;
/** A picture's icon (`Pic`: a group's people icon, `i-users`, where a person has an initial). */
const picIcon = (app, sel) => app.run(`document.querySelector(${J(sel + " .apic use")})?.getAttribute('href') ?? ''`);

test("a group in the Assistant: its line and people, its title renamed in place, its people named live in its chat with Undo, a waiting group named and counted as a group", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    for (const [width, mode] of [[1440, "ink"], [390, "paper"]]) {
      step(`${width}px ${mode}: the Approved list tells the group apart by its icon and its line with its people`);
      await assistantAt(app, "approved", null, { width, mode });
      const row = `.asx .alp .ait[data-id=${J(FAMILY)}]`;
      await app.until(`!!document.querySelector(${J(row)})`);
      assert.equal(await app.run(`document.querySelector(${J(row + " .anm")}).textContent`), "Family group");
      // The redesign's group line (`groupLine`), where main drew a "Group, 5 people" badge.
      assert.equal(await app.run(`document.querySelector(${J(row + " .al3 > span")})?.textContent.trim()`), "iMessage group, 5 people");
      assert.equal(await picIcon(app, row), "#i-users");
    }

    step("the group's page: its title, its line, and its people as they are told apart");
    await assistantAt(app, "approved", FAMILY);
    assert.equal(await app.run(`document.querySelector(${J(TITLE)}).textContent`), "Family group");
    assert.equal(await app.run(`document.querySelector(${J(HEAD + " .ameta > span:not(.atb)")})?.textContent.trim()`), "iMessage group, 5 people");
    assert.equal(await picIcon(app, HEAD), "#i-users");
    await app.until(`!!document.querySelector('.asx .adp [data-sec=people] .amems')`);
    // [name, handle under it, the row's last word, whether it can be named]. The owner is "You" and is not named here.
    const people = await app.run(
      `[...document.querySelectorAll('.asx .adp [data-sec=people] .amems > li')].map((li) => [li.querySelector('.amemb .anm, .amemn > b')?.textContent, li.querySelector('.amemb .al2, .amemn > .aq')?.textContent ?? '', li.querySelector('.amemb .aat')?.textContent.trim() ?? '', !!li.querySelector('button.amemb')])`,
    );
    assert.deepEqual(people, [
      // A known contact, by their contact's name (the redesign drops main's "Contact" tag).
      ["Sam", "+1 555 010 0120", "Rename", true],
      ["Aunt May", "+1 555 010 0177", "Rename", true],
      // Known only by the name the line showed (`seen_name`): listed by it, over the handle. The redesign's row ends
      // in "Rename" for any name it shows (`known`), where main said "Name" until one was given.
      ["Rami", "+1 555 010 0188", "Rename", true],
      ["+1 555 010 0166", "", "Name", true],
      ["You", "+1 555 010 0104", "", false],
    ]);
    assert.equal(await app.run(`document.querySelectorAll('.asx .adp [data-sec=people] > p.aq').length`), 1, "one quiet hint");
    assert.equal(await app.run(`document.querySelector('.asx .adp [data-sec=people] > p.aq').textContent`), PEOPLE_HINT);

    step("its chat: each person's run under who they are now; two Ramis are two runs, marked as names they gave themselves; the owner is You");
    await view(app, "Chat");
    assert.deepEqual(await headers(app), [
      ["Aunt May", "", ""],
      ["Sam", "", ""],
      ["Aunt May", "", ""],
      ["You", "own", ""],
      ["~Rami", "prov", "+1 555 010 0188"],
      ["~Rami", "prov", "+1 555 010 0166"],
      ["Aunt May", "", ""],
    ]);
    assert.ok(await app.run(`[...document.querySelectorAll('.asx .athr .atmh b.prov .sr')].every((s) => /^ \\(unverified, \\+1 555 010 01(88|66)\\)$/.test(s.textContent))`), "a screen reader hears the handle beside a name they gave themselves");
    // The `~` is for the eye: a screen reader hears "Rami (unverified, +1 555 010 0188)", as in the channel chat (`senderWords`).
    assert.ok(await app.run(`[...document.querySelectorAll('.asx .athr .atmh b.prov')].every((b) => b.firstElementChild?.getAttribute('aria-hidden') === 'true' && b.firstElementChild.textContent === '~')`), "the ~ is hidden from a screen reader");

    step("an SMS in Aunt May's name or yours: a run of its own, marked beside the name, never You");
    await assistantAt(app, "approved", FAMILY, { opts: { sms: true } });
    await view(app, "Chat");
    assert.deepEqual((await headers(app)).slice(-3), [["Aunt May", "", ""], ["Aunt May", "sms", ""], ["+1 555 010 0104", "sms", ""]]);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.asx .athr .atmh')].map((h) => h.querySelector('b.sms + .amark')?.textContent ?? '').slice(-3)`), ["", "(SMS, unverified)", "(SMS, unverified)"]);
    await assistantAt(app, "approved", FAMILY);

    step("the title renamed in place: Rename, typed, Enter sends assistant.contact.update with the name, and its toast offers Undo");
    await view(app, "Settings");
    // The redesign's pencil is "Rename" beside the heading it renames, and its field "Name" (main: "Rename Family group", "Group name").
    assert.equal(await app.run(`document.querySelector(${J(PENCIL)}).getAttribute('aria-label')`), "Rename");
    await click(app, PENCIL);
    await app.until(`document.activeElement?.matches(${J(FIELD)})`);
    assert.equal(await app.run(`document.querySelector(${J(FIELD)}).getAttribute('aria-label')`), "Name");
    assert.equal(await app.run(`document.querySelector(${J(FIELD)}).value`), "Family group", "the field holds the name it renames");
    assert.equal(await app.run(`document.querySelector(${J(FIELD)}).placeholder`), "Group chat", "emptied, a group is Group chat, never one of its people");
    await typeIn(app, FIELD, "  Cousins  ");
    await key(app, FIELD, "Enter");
    await app.until(`__pill.assistant.sent().at(-1)?.name === 'assistant.contact.update'`);
    assert.deepEqual((await lastSent(app)).args, { contact: FAMILY, name: "Cousins" });
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Cousins'`);
    await app.until(`document.activeElement?.matches(${J(PENCIL)})`);
    await app.until(toastSays("Renamed to Cousins"));
    await undoToast(app);
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Family group'`);

    step("Escape, and Cancel (pressed as a finger does), keep the name as it was and send nothing");
    for (const how of ["Escape", "Cancel"]) {
      const before = await sentCount(app);
      await click(app, PENCIL);
      await app.until(`!!document.querySelector(${J(FIELD)})`);
      await typeIn(app, FIELD, "Nope");
      if (how === "Escape") await key(app, FIELD, "Escape");
      else {
        await app.run(`(() => { const b = document.querySelector(${J(HEAD + " button.arn-x")}); b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true })); document.querySelector(${J(FIELD)}).blur(); b.click(); })()`);
      }
      await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Family group'`);
      await sleep(150);
      assert.equal(await sentCount(app), before, `${how} sent nothing`);
    }

    // The lockstep's rename saves on Enter alone (R5): leaving the field neither saves nor cancels, and Cancel's press
    // keeps the focus in the field (its pointerdown is prevented), so only Cancel's own click cancels.
    step("Cancel pressed by a mouse and dragged off before it is let go: nothing cancelled, the field keeps its words and Enter saves");
    await click(app, PENCIL);
    await app.until(`document.activeElement?.matches(${J(FIELD)})`);
    await typeIn(app, FIELD, "Cousins");
    // As a browser does it: the press (which keeps the focus), then let go off Cancel (no click, no pointercancel).
    // A synthetic press moves no focus by itself: what keeps it in the field is Cancel's pointerdown being prevented.
    const kept = await app.run(`(() => { const b = document.querySelector(${J(HEAD + " button.arn-x")}); const down = new PointerEvent('pointerdown', { bubbles: true, cancelable: true, pointerId: 7, pointerType: 'mouse' }); b.dispatchEvent(down); document.body.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 7, pointerType: 'mouse' })); return down.defaultPrevented; })()`);
    assert.equal(kept, true, "Cancel's press is prevented, so a real one never takes the focus from the field");
    await sleep(150);
    assert.equal(await app.run(`document.activeElement?.matches(${J(FIELD)}) ?? false`), true, "the focus stays in the field");
    assert.equal(await app.run(`document.querySelector(${J(FIELD)})?.value`), "Cousins", "the field kept what was typed");
    await key(app, FIELD, "Enter");
    await app.until(`__pill.assistant.sent().at(-1)?.name === 'assistant.contact.update'`);
    assert.deepEqual((await lastSent(app)).args, { contact: FAMILY, name: "Cousins" });
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Cousins'`);
    await undoToast(app);
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Family group'`);

    step("a right-click on Cancel presses nothing: the field stays open and Enter saves");
    await click(app, PENCIL);
    await app.until(`document.activeElement?.matches(${J(FIELD)})`);
    await typeIn(app, FIELD, "Cousins");
    await app.run(`(() => { const b = document.querySelector(${J(HEAD + " button.arn-x")}); b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', button: 2, buttons: 2 })); b.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 1, pointerType: 'mouse', button: 2 })); return true; })()`);
    await sleep(150);
    assert.equal(await app.run(`document.querySelector(${J(FIELD)})?.value`), "Cousins", "nothing cancelled");
    await key(app, FIELD, "Enter");
    await app.until(`__pill.assistant.sent().at(-1)?.name === 'assistant.contact.update' && __pill.assistant.sent().at(-1)?.args?.name === 'Cousins'`);
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Cousins'`);
    await undoToast(app);
    await app.until(`document.querySelector(${J(TITLE)})?.textContent === 'Family group'`);

    step("one of its people named in place: member_names with their line, address and kind; their messages take the name at once");
    await click(app, person(3) + " button.amemb");
    await app.until(`!!document.querySelector(${J(person(3) + " input.arn-in")})`);
    assert.equal(await app.run(`document.querySelector(${J(person(3) + " input.arn-in")}).getAttribute('aria-label')`), "Name for Rami");
    await typeIn(app, person(3) + " input.arn-in", "Uncle Rami");
    await key(app, person(3) + " input.arn-in", "Enter");
    await app.until(`__pill.assistant.sent().at(-1)?.args?.member_names !== undefined`);
    assert.deepEqual((await lastSent(app)).args, { contact: FAMILY, member_names: [{ channel: "iMessage", address: "+1 555 010 0188", kind: "phone", name: "Uncle Rami" }] });
    await app.until(`document.querySelector(${J(person(3) + " .amemb .anm")})?.textContent === 'Uncle Rami'`);
    await app.until(toastSays("Name saved"));
    await view(app, "Chat");
    assert.deepEqual((await headers(app)).slice(4, 6), [["Uncle Rami", "", ""], ["~Rami", "prov", "+1 555 010 0166"]]);

    step("Undo puts their name back, on their messages too");
    await undoToast(app);
    await app.until(`[...document.querySelectorAll('.asx .athr .atm:not(.ame) .atmh b')].map(${SHOWN}).filter((t) => t === '~Rami').length === 2`);

    step("a name given cleared: empty sends null, and says so");
    await view(app, "Settings");
    await click(app, person(2) + " button.amemb");
    await app.until(`!!document.querySelector(${J(person(2) + " input.arn-in")})`);
    await typeIn(app, person(2) + " input.arn-in", "   ");
    await key(app, person(2) + " input.arn-in", "Enter");
    await app.until(`__pill.assistant.sent().at(-1)?.args?.member_names?.[0]?.address === '+1 555 010 0177'`);
    assert.equal((await lastSent(app)).args.member_names[0].name, null);
    await app.until(toastSays("Name cleared"));

    step("a waiting group: its line counts it as the hub will keep it, named as a group (never its first writer), approved with the name given");
    await assistantAt(app, "requests", PADEL);
    const waiting = `.asx .alp .ait[data-id=${J(PADEL)}]`;
    assert.equal(await app.run(`document.querySelector(${J(waiting + " .anm")})?.textContent`), "Padel Sat 8am");
    assert.equal(await app.run(`document.querySelector(${J(waiting + " .al3 > span")})?.textContent.trim()`), "iMessage group, 3 people");
    assert.equal(await app.run(`document.querySelector(${J(TITLE)}).textContent`), "Padel Sat 8am");
    // The redesign's group line in the page head, where main drew a "Group, 3 people" badge.
    assert.equal(await app.run(`document.querySelector(${J(HEAD + " .ameta > span")})?.textContent.trim()`), "iMessage group, 3 people");
    assert.equal(await picIcon(app, HEAD), "#i-users");
    assert.equal(await app.run(`document.querySelector('.asx .adp [data-sec=name] .afld > span').textContent`), "Group name");
    assert.equal(await app.run(`document.querySelector('.asx .adp [data-sec=name] input').placeholder`), "Padel Sat 8am");
    assert.equal(await app.run(`document.querySelector('.asx .adp [data-sec=name] input').value`), "Padel Sat 8am");
    await typeIn(app, ".asx .adp [data-sec=name] input", "Saturday padel");
    assert.ok(await app.run(`(() => { const b = [...document.querySelectorAll('.asx .adp .aacts button')].find((b) => b.textContent.trim() === 'Approve as Read only'); b?.click(); return !!b; })()`));
    await app.until(`__pill.assistant.sent().at(-1)?.name === 'assistant.contact.approve'`);
    assert.equal((await lastSent(app)).args.name, "Saturday padel");
  } finally {
    await app.close();
  }
});
