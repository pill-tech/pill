// A new workspace and a new device, against a real hub: the setup guide opened by itself once (src/onboarding), the
// Assistant's first-run card on Home until the first thread, a message sent before anything is set up (its draft kept, what to connect said, no thread made), and the
// sign-in page when the address the app was opened from gives no
// hub: what is wrong, then signed in from an address that does.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, generateKeyPairSync } from "node:crypto";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

// The setup guide as it was is drawn only on a hub that does not offer the rebuilt one (`onboarding/flow/on.ts`): the
// demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-onboarding_flow" });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const step = (what) => console.log(`step: ${what}`);
const text = (sel) => `[...document.querySelectorAll(${JSON.stringify(sel)})].map(e => e.textContent.trim())`;
const click = (sel) => `(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return false; e.click(); return true; })()`;
const wait = async (ok, ms = 10_000) => {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 100))) if (ok()) return true;
  return ok();
};
/**
 * The lockup in a header: which drawing shows (0 Ink, 1 Paper), its width, and every url(#id) it paints with that
 * does not resolve, once in the document, inside that drawing. Both drawings sit in the DOM at once.
 */
const lockup = (sel) => `(() => {
  const w = document.querySelector(${JSON.stringify(sel)});
  const svgs = [...w.querySelectorAll(':scope > svg')];
  const shown = svgs.filter((s) => getComputedStyle(s).display !== 'none');
  const s = shown[0];
  const bad = [];
  for (const el of s.querySelectorAll('[fill^="url(#"], [stroke^="url(#"]')) {
    const v = el.getAttribute('fill')?.startsWith('url(#') ? el.getAttribute('fill') : el.getAttribute('stroke');
    const id = v.slice(5, v.indexOf(')'));
    const all = document.querySelectorAll('[id="' + id + '"]');
    if (all.length !== 1 || !s.contains(all[0])) bad.push(id);
  }
  return { drawings: svgs.length, shown: shown.length, which: svgs.indexOf(s), width: Math.round(s.getBoundingClientRect().width), gradients: s.querySelectorAll('[fill^="url(#"]').length, bad };
})()`;
/** Types into a field and sends its form. */
const submit = (form, field, value) => `(() => { const f = document.querySelector(${JSON.stringify(form)}); const i = f?.querySelector(${JSON.stringify(field)}); if (!i) return false; i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('input', { bubbles: true })); f.requestSubmit(); return true; })()`;

test("a new workspace: the Assistant's first-run card, and a message sent before setup keeps its draft", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    // The stand-in gives even a bare workspace Antigravity's sign-in (demo/run.mjs): taken off, so nothing here can
    // run a Home thread yet and the hub says so.
    for (const a of rows(app.hub, "account")) {
      const gone = cmd(app.hub, "account.remove", { account: a.name });
      assert.ok(gone.ok, JSON.stringify(gone));
    }
    await app.until(`(__pill.the().list({ kind: 'account' }) ?? ['unread']).length === 0`, 15_000);
    step("the setup guide: opened by itself on a workspace that cannot run anything yet");
    // Opened again now that nothing can run: the guide is decided on the hub's first word, once the copy is whole.
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.onb #onb-h')`, 30_000);
    assert.equal(await app.run(`document.querySelector('.onb #onb-h').textContent.trim()`), "Welcome to Pill");
    assert.match(await app.run(`location.hash`), /^#\/onboarding$/, "the guide is a screen of its own");
    const welcome = await app.run(`document.querySelector('.onb').textContent`);
    // The machine is connected already: it is never asked for, and a harness is never a program.
    assert.doesNotMatch(welcome, /Connect a machine|Program/);
    assert.ok(!(await app.run(`/[\u00b7\u2014\u2013]/.test(document.querySelector('.onb').textContent)`)), "no mid-dot, em dash or en dash");
    assert.ok(await app.run(`!!document.querySelector('.onb').closest('[role=dialog]')`), "a dialog");
    step("the guide: a refused name stays typed, says why and holds the guide open; a saved one never flashes back");
    await app.run(`[...document.querySelectorAll('.onb a')].find((a) => a.textContent.trim() === 'Skip to setup').click()`);
    await app.until(`!!document.querySelector('.onb #onb-name') && location.hash === '#/onboarding/assistant'`);
    // The hub refuses the first rename (a stand-in refusal); Later waits on the save and stays.
    await app.run(`(() => { const p = __pill.the(); const was = p.send.bind(p); window.__nameRefused = 0; p.send = (n, a, o) => n === 'workspace.name_assistant' && !window.__nameRefused++ ? { answer: Promise.resolve({ ok: false, reason: 'Not now' }) } : was(n, a, o); return true; })()`);
    await app.run(`(() => { const i = document.querySelector('#onb-name'); i.value = 'Moss'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.onb .onb-later').click()`);
    await app.until(`document.querySelector('#onb-name-s.bad')?.textContent.trim().length > 0`);
    assert.ok(await app.run(`!!document.querySelector('.onb')`), "the guide stays open on a refused name");
    assert.equal(await app.run(`location.hash`), "#/onboarding/assistant", "on the assistant step");
    assert.equal(await app.run(`document.querySelector('#onb-name').value`), "Moss", "the name as typed");
    // Sent again: saved, and the field keeps the new name from the moment it is sent until the workspace carries it.
    // Every frame's field value, read until the workspace carries the name.
    await app.run(`(() => { window.__seen = []; window.__watch = true; const tick = () => { if (!window.__watch) return; const i = document.querySelector('#onb-name'); if (i) window.__seen.push(i.value); requestAnimationFrame(tick); }; tick(); document.querySelector('.onb-name').requestSubmit(); return true; })()`);
    await app.until(`document.querySelector('#onb-name-s')?.textContent.trim() === 'Saved'`);
    // The hub keeps it, and the page has had time to hear back from it.
    for (let i = 0; i < 150 && rows(app.hub, "workspace")[0]?.assistant_name !== "Moss"; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(rows(app.hub, "workspace")[0]?.assistant_name, "Moss");
    await new Promise((r) => setTimeout(r, 1_000));
    assert.deepEqual(await app.run(`(window.__watch = false, [...new Set(window.__seen)].filter((v) => v !== 'Moss'))`), [], "the field never shows the old name again");
    assert.equal(await app.run(`document.querySelector('#onb-name').value`), "Moss");
    await app.run(`document.querySelector('.onb .onb-later').click()`);
    await app.until(`!document.querySelector('.onb')`);
    assert.equal(await app.run(`localStorage.getItem('pill.welcome-seen')`), "1");
    assert.doesNotMatch(await app.run(`location.hash`), /onboarding/, "closed into Home");
    // Closed once, it stays closed.
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await new Promise((r) => setTimeout(r, 1_500));
    assert.equal(await app.run(`document.querySelectorAll('.onb').length`), 0);

    step("first run");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.gs')`, 20_000);
    // A harness is a harness, never a program, and the machine is never asked for.
    assert.equal(await app.run(`document.querySelector('.gs #gs-h').textContent`), "Set up Pill");
    const card = await app.run(`document.querySelector('.gs').textContent`);
    assert.doesNotMatch(card, /Hive|Program|Roles|Connect a machine/);
    // What is still missing is its way in: it opens the Settings page where it is done (Settings is a place, 7.12:
    // Harnesses is Models' page), and Back (the sidebar header's: the list has none of its own beside it then) leads home
    // again.
    // The one added and not set up is named, and its own page is where it is signed in; none, or several: Models.
    const addedNow = () => rows(app.hub, "harness").filter((h) => h.state !== "available").map((h) => h.name);
    const had = addedNow();
    const wayIn = (words) => app.until(`(${text(".gs button.gr")}).join('|') === ${JSON.stringify(words)}`, 15_000);
    for (const h of had.filter((h) => h !== "claude-code")) assert.ok(cmd(app.hub, "harness.remove", { harness: h }).ok, h);
    if (!had.includes("claude-code")) assert.ok(cmd(app.hub, "harness.add", { name: "claude-code", version: "1" }).ok);
    await wayIn("Connect Claude");
    await app.run(click(".gs button.gr"));
    await app.until(`location.hash === '#/settings/models/claude-code' && !!document.querySelector('.us-page')`, 15_000);
    await app.run(`(__pillRoute.back(), true)`);
    await app.until(`!location.hash.startsWith('#/settings') && !!document.querySelector('.gs button.gr')`, 15_000);
    assert.ok(cmd(app.hub, "harness.add", { name: "codex", version: "1" }).ok);
    await wayIn("Connect AI");
    for (const h of addedNow()) assert.ok(cmd(app.hub, "harness.remove", { harness: h }).ok, h);
    await wayIn("Connect AI");
    await app.run(click(".gs button.gr"));
    await app.until(`location.hash.startsWith('#/settings/models') && document.querySelector('.us-page #us-t')?.textContent.trim() === 'Models'`, 15_000);
    await app.run(`(__pillRoute.back(), true)`);
    await app.until(`!location.hash.startsWith('#/settings') && !!document.querySelector('#msg')`, 15_000);

    for (const h of had) assert.ok(cmd(app.hub, "harness.add", { name: h, version: "1" }).ok, h);
    step("sent before setup: the draft stays, the banner says what to connect, no thread is made");
    // A bare workspace has no account (and no harness unless the hub was given its own): never ready.
    const status = await app.run(`__pill.the().read('hub.status', {})`);
    assert.equal(status?.setup?.ready, false, `a bare workspace is not set up: ${JSON.stringify(status?.setup)}`);
    // The composer reads the same when the accounts change: given a moment to.
    await new Promise((r) => setTimeout(r, 500));
    const threadsBefore = rows(app.hub, "thread").length;
    // Every thread.create the composer sends, counted: it knows nothing can run, so it must send none.
    await app.run(`(() => { const p = __pill.the(); const was = p.send.bind(p); window.__creates = 0; p.send = (n, a, o) => (n === 'thread.create' && window.__creates++, was(n, a, o)); return true; })()`);
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Plan my week') : (t.value = 'Plan my week')); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const twoEnters = `(() => { const t = document.querySelector('#msg'); const k = () => t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); k(); k(); return true; })()`;
    const CONNECT = /^Connect (a harness|a provider or account|a harness and a provider or account) to run this$/;
    await app.run(twoEnters);
    assert.match(await app.until(`document.querySelector('.sub-setup span')?.textContent`, 15_000), CONNECT);
    // Given time to make a thread it should not: none is asked for or made, and the exact words are still in the composer.
    await new Promise((r) => setTimeout(r, 1_000));
    assert.equal(await app.run(`window.__creates`), 0, "nothing to run on: no thread.create is sent");
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Plan my week");
    assert.ok(!(await app.run(`location.hash.includes('/t/')`)), "still on Home");
    assert.equal(rows(app.hub, "thread").length, threadsBefore, "no dead thread");
    assert.equal(await app.run(`document.querySelector('.cmpw:not([data-parked] *)[data-refused]')?.textContent ?? ''`), "", "no error beside the banner");
    // Its button opens where the missing part is connected: Models' page in Settings, and Back home to the draft.
    await app.run(`document.querySelector('.sub-setup .btn').click()`);
    await app.until(`location.hash.startsWith('#/settings/models') && document.querySelector('.us-page #us-t')?.textContent.trim() === 'Models'`, 15_000);
    await app.run(`(__pillRoute.back(), true)`);
    await app.until(`!location.hash.startsWith('#/settings') && !!document.querySelector('#msg')`, 15_000);
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Plan my week", "the draft outlives the setup window");

    step("sent before the app knows what can run: a double Enter asks the hub once, and its refusal keeps the draft too");
    // What new work runs on (`settings.defaults`) held back from here to the end of the late answers below: a composer
    // drawn meanwhile does not know that nothing can run, and leaves the last word to the hub.
    await app.run(`(() => { const p = __pill.the(); window.__wasRead = p.read.bind(p); p.read = (n, ...a) => (n === 'settings.defaults' ? new Promise(() => {}) : window.__wasRead(n, ...a)); return true; })()`);
    await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
    await app.until(`!document.querySelector('#msg')`, 15_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`document.querySelector('#msg')?.value === 'Plan my week'`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.sub-setup')`), false, "a new composer, no banner yet");
    // It reads whether the hub is set up as it is drawn: given a moment to.
    await new Promise((r) => setTimeout(r, 500));
    await app.run(twoEnters);
    assert.match(await app.until(`document.querySelector('.sub-setup span')?.textContent`, 15_000), CONNECT);
    await new Promise((r) => setTimeout(r, 1_000));
    assert.equal(await app.run(`window.__creates`), 1, "a double Enter sends one thread.create");
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Plan my week");
    assert.ok(!(await app.run(`location.hash.includes('/t/')`)), "still on Home");
    assert.equal(rows(app.hub, "thread").length, threadsBefore, "no dead thread");
    assert.equal(await app.run(`document.querySelector('.cmpw:not([data-parked] *)[data-refused]')?.textContent ?? ''`), "", "no error beside the banner");

    step("a late yes to a Home send: the words go, but nothing the member has since is taken or opened");
    // The hub's answer held back 1.5 s; what reaches the thread is counted, nothing else is sent to the hub.
    const slowCreate = `(() => { const p = __pill.the(); window.__wasSend ??= p.send.bind(p); window.__sent = []; p.send = (n, a, o) => { if (n === 'thread.create') return { answer: new Promise((r) => setTimeout(() => r({ ok: true }), 1500)) }; if (n === 'thread.send') { window.__sent.push(a); return { answer: Promise.resolve({ ok: true }) }; } return window.__wasSend(n, a, o); }; return true; })()`;
    const type = (words) => `(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify(words)}) : (t.value = ${JSON.stringify(words)})); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
    const enter = `document.querySelector('#msg').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`;
    await app.run(slowCreate);
    // Edited while it was on its way: the edit stays, and Home stays.
    await app.run(type("Plan my week"));
    await app.run(enter);
    await new Promise((r) => setTimeout(r, 300));
    await app.run(type("Plan my month instead"));
    await app.until(`window.__sent.length === 1`, 10_000);
    assert.equal(await app.run(`window.__sent[0].text`), "Plan my week", "the words as sent");
    await new Promise((r) => setTimeout(r, 500));
    assert.ok(!(await app.run(`location.hash.includes('/t/')`)), "not taken to the thread after an edit");
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Plan my month instead", "the edit kept");
    // Gone elsewhere while it was on its way: no screen changes under them, and the draft as sent is not left to send twice.
    await app.run(type("Plan the offsite"));
    await app.run(enter);
    await new Promise((r) => setTimeout(r, 200));
    await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
    await app.until(`window.__sent.length === 2`, 10_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.match(await app.run(`location.hash`), /usage/, "still where they went");
    assert.equal(await app.run(`sessionStorage.getItem('pill:draft:new:home') ?? ''`), "", "the sent draft is not kept");

    step("a late yes with a reference and a brief: what went is not left on the draft, and a brief opened since stays");
    // The same held-back answer, and what goes with the words counted too.
    await app.run(`(() => { const p = __pill.the(); window.__sent = []; p.send = (n, a, o) => { if (n === 'thread.create') return { answer: new Promise((r) => setTimeout(() => r({ ok: true }), 1500)) }; if (n === 'thread.send' || n === 'thread.send_attached') { window.__sent.push(a); return { answer: Promise.resolve({ ok: true }) }; } return window.__wasSend(n, a, o); }; return true; })()`);
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`);
    const brief = (title) => ({ project: null, kind: "New role", title, facts: [], instruction: `Write ${title}` });
    await app.run(`(() => { __pill.briefs.set(${JSON.stringify(brief("First brief"))}); return true; })()`);
    await app.run(`__pill.canvas.addRef('new:home', { kind: 'thread', id: 'thr_sent_ref', title: 'Sent along' })`);
    await app.until(`!!document.querySelector('#msg')`);
    await app.run(type("Draft the role"));
    await app.run(enter);
    await new Promise((r) => setTimeout(r, 300));
    // Since Send: the words edited, another reference added, another brief opened.
    await app.run(type("Draft the role, but shorter"));
    await app.run(`__pill.canvas.addRef('new:home', { kind: 'thread', id: 'thr_added_since', title: 'Added since' })`);
    await app.run(`(() => { __pill.briefs.set(${JSON.stringify(brief("Second brief"))}); return true; })()`);
    await app.until(`window.__sent.length === 1`, 10_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.deepEqual(await app.run(`window.__sent[0].refs`), [{ kind: "thread", id: "thr_sent_ref" }], "the reference as sent");
    assert.match(await app.run(`window.__sent[0].text`), /Write First brief/, "the brief as sent");
    assert.deepEqual(await app.run(`__pill.canvas.refs('new:home').then((r) => r.map((x) => x.id))`), ["thr_added_since"], "the sent reference is off the draft, the one added since stays");
    assert.equal(await app.run(`__pill.briefs.get()?.title ?? null`), "Second brief", "a brief opened since stays");
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Draft the role, but shorter", "the edit kept");
    // The brief and the words cleared: the next steps send nothing.
    await app.run(`(() => { __pill.briefs.set(null); return true; })()`);
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, '') : (t.value = '')); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);

    await app.run(`(() => { const p = __pill.the(); p.send = window.__wasSend; p.read = window.__wasRead; return true; })()`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);

    step("first thread");
    // The record has a thread: the first-run card is gone. (A bare workspace has no harness yet, so it is made in a
    // project: naming one is what lets a thread be made before setup.)
    const project = cmd(app.hub, "project.create", { name: "First steps" });
    assert.ok(project.ok, JSON.stringify(project));
    const made = cmd(app.hub, "thread.create", { title: "First", project: project.result?.output?.row?.id ?? project.output?.row?.id ?? rows(app.hub, "project").find((p) => p.name === "First steps")?.id });
    assert.ok(made.ok, JSON.stringify(made));
    await app.until(`!document.querySelector('.gs')`, 20_000);

    step("a populated workspace with its accounts removed: no setup guide, even on a device that never closed it");
    // Still unable to run anything (no account), but it holds a project and a thread now: a new device or a
    // cleared browser opens it without the welcome.
    assert.equal((await app.run(`__pill.the().read('hub.status', {})`))?.setup?.ready, false);
    await app.run(`(() => { localStorage.removeItem('pill.welcome-seen'); return true; })()`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.until(`(__pill.the().list({ kind: 'thread', limit: 1 }) ?? []).length === 1`, 15_000);
    await new Promise((r) => setTimeout(r, 1_500));
    assert.equal(await app.run(`document.querySelectorAll('.onb').length`), 0, "no setup guide on a populated workspace");
    assert.equal(await app.run(`localStorage.getItem('pill.welcome-seen')`), null);
  } finally {
    await app.close();
  }
});

test("a device the address gives no hub: the sign-in page says where to pair, what is wrong with a typed address, then signs in from one that does", async (t) => {
  const app = await openApp({ gate: true, signal: t.signal });
  try {
    // The page's own address serves the app alone (a 404 for /pill.json): nothing is wrong yet, so nothing is said
    // against an address the person never typed. The field is empty and the hint says where a pairing link is made.
    step("no hub here: calm, empty, where a pairing link is made");
    assert.equal(await app.run(`document.querySelector('.gate h1').textContent`), "Sign in");
    assert.equal(await app.run(`document.querySelector('.gate #si-e')`), null);
    assert.equal(await app.run(`document.querySelector('.gate input').value`), "");
    assert.equal(await app.run(`document.querySelector('.gate input').getAttribute('aria-invalid')`), null);
    assert.equal(await app.run(`document.querySelector('#si-h').textContent.trim()`), "Make a pairing link in Settings, Devices on a signed-in screen");
    assert.equal(await app.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-h");

    step("an address typed here that gives no hub: said, and the field marked");
    assert.ok(await app.run(submit(".gate form", "input", `http://127.0.0.1:${app.port}`)));
    await app.until(`document.querySelector('.gate #si-e')?.textContent === 'No Pill at this address.'`, 20_000);
    assert.equal(await app.run(`document.querySelector('.gate input').getAttribute('aria-invalid')`), "true");
    // No hub behind this page: the hint stays beside what went wrong.
    assert.equal(await app.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-e si-h");

    step("the lockup, in Paper and then in Ink: the drawing for the mode, 120px wide, its gradients its own");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
    await app.until(`!!document.querySelector('.gate[data-mode=paper] .wmk svg')`, 30_000);
    assert.deepEqual(await app.run(lockup(".gate .wmk")), { drawings: 2, shown: 1, which: 1, width: 120, gradients: 2, bad: [] });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.until(`!!document.querySelector('.gate[data-mode=ink] .wmk svg')`, 30_000);
    assert.deepEqual(await app.run(lockup(".gate .wmk")), { drawings: 2, shown: 1, which: 0, width: 120, gradients: 2, bad: [] });

    step("no answer");
    assert.ok(await app.run(submit(".gate form", "input", "127.0.0.1:1")));
    await app.until(`document.querySelector('.gate #si-e')?.textContent === 'No answer. Check that Pill is open on your other device.'`, 20_000);
    assert.equal(await app.run(`document.querySelector('.gate button[type=submit]').textContent.trim()`), "Try again");
    assert.equal(await app.run(`document.querySelector('.gate input').value`), "127.0.0.1:1", "what was typed is there to try again");

    step("signed in");
    assert.ok(await app.run(submit(".gate form", "input", `http://localhost:${app.port}`)));
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    assert.equal(await app.run(`document.querySelectorAll('.gate').length`), 0);
    // Kept on the device: the next start goes straight to the hub.
    assert.match(await app.run(`JSON.parse(localStorage.getItem('pill.hub')).url`), new RegExp(`^ws://localhost:${app.port}/feed`));
  } finally {
    await app.close();
  }
});

/**
 * The sign-in page's lockup against the form: every visible part of the form, its rectangle, against the shown
 * drawing's grown by the brand's 8px clear space. What overlaps, and the smallest gap below the drawing.
 */
const clear = `(() => {
  const w = document.querySelector('.gate .wmk');
  const s = [...w.querySelectorAll(':scope > svg')].find((x) => getComputedStyle(x).display !== 'none');
  const d = s.getBoundingClientRect();
  const k = { l: d.left - 8, t: d.top - 8, r: d.right + 8, b: d.bottom + 8 };
  const over = [];
  let gap = Infinity;
  for (const el of document.querySelectorAll('.gate .gc, .gate .gc *')) {
    const cs = getComputedStyle(el);
    if (cs.visibility === 'hidden' || cs.display === 'none' || el.closest('.sr')) continue;
    for (const r of el.getClientRects()) {
      if (r.width < 1 || r.height < 1) continue;
      if (r.left < k.r && r.right > k.l && r.top < k.b && r.bottom > k.t) over.push((el.getAttribute('class') || el.tagName.toLowerCase()) + '@' + Math.round(r.top));
      gap = Math.min(gap, r.top - d.bottom);
    }
  }
  return { phone: document.querySelector('.gate').classList.contains('phn'), over, gap: Math.floor(gap) };
})()`;

test("a phone's sign-in page: the lockup keeps its clear space from the form, in Ink and in Paper", async (t) => {
  const app = await openApp({ gate: true, width: 390, height: 844, signal: t.signal });
  try {
    for (const mode of ["ink", "paper"]) {
      step(`390 x 844, ${mode}`);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}` });
      await app.until(`!!document.querySelector('.gate[data-mode=${mode}] .wmk svg') && !!document.querySelector('.gate .gc h1')`, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      assert.deepEqual(await app.run(lockup(".gate .wmk")), { drawings: 2, shown: 1, which: mode === "paper" ? 1 : 0, width: 120, gradients: 2, bad: [] });
      const got = await app.run(clear);
      assert.equal(got.phone, true, "the sign-in page is drawn for a phone");
      assert.deepEqual(got.over, [], `nothing of the form inside the lockup's clear space (${mode})`);
      assert.ok(got.gap >= 8, `the form starts ${got.gap}px below the drawing (needs 8, ${mode})`);
    }
  } finally {
    await app.close();
  }
});

// The hub serves the app itself and hands no token by its address (`/pill.json` answers `{ url: "/" }`): this
// screen is not paired yet, and is told where a pairing link is made. A pairing link pasted as the address, or one
// opened in this tab (only the fragment changes, so nothing loads again), pairs it then and there.
const HUB_SERVED = `{ const f = window.fetch; window.fetch = (u, o) => String(u?.url ?? u).endsWith('/pill.json') ? Promise.resolve(new Response('{"url":"/"}', { headers: { 'content-type': 'application/json' } })) : f(u, o); }`;

test("a screen the hub serves with no token: not paired yet, where to pair, and a pairing link pasted or opened pairs it", async (t) => {
  const app = await openApp({ gate: true, signal: t.signal });
  try {
    step("not paired yet, and where a link is made");
    const page = await app.page(`http://127.0.0.1:${app.port}/`, { script: HUB_SERVED });
    try {
      await page.until(`!!document.querySelector('.gate #si-e')`, 30_000);
      assert.equal(await page.run(`document.querySelector('#si-e').textContent`), "Found it. Now paste the pairing link from that device.");
      assert.equal(await page.run(`document.querySelector('#si-h').textContent.trim()`), "Make a pairing link in Settings, Devices on a signed-in screen");
      assert.equal(await page.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-e si-h");
      assert.doesNotMatch(await page.run(`document.querySelector('.gate').textContent`), /·/);

      step("a pairing link pasted as the address: the pairing screen, for that link");
      // A direct link's key as a hub mints one (`hpk_…`): a pasted direct link is read whole first (`parsePairLink`).
      assert.ok(await page.run(submit(".gate form", "input", `http://127.0.0.1:${app.port}/#k=hpk_0123456789abcdef0123&t=pt_pasted`)));
      await page.until(`!!document.querySelector('.gate .gpr')`, 10_000);
    } finally {
      await page.close();
    }

    step("a link opened in the same tab: the pairing screen, for that link");
    const tab = await app.page(`http://127.0.0.1:${app.port}/`, { script: HUB_SERVED });
    try {
      await tab.until(`document.querySelector('#si-e')?.textContent === 'Found it. Now paste the pairing link from that device.'`, 30_000);
      await tab.run(`location.hash = '#k=hubkey&t=pt_opened'; true`);
      await tab.until(`!!document.querySelector('.gate .gpr')`, 10_000);
      assert.equal(await tab.run(`location.hash`), "", "gone from the address before the hub answers");
      // Not reached (this stand-in hub has no feed at "/"): said with Retry, and the link it tries is the new one.
      await tab.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      assert.equal(await tab.run(`location.hash`), "", "the link leaves the address as soon as it is read");
    } finally {
      await tab.close();
    }
  } finally {
    await app.close();
  }
});

// The iOS app as the page sees it. `?scan=` is what its camera answers: a code's text, or a fault (`!DENIED`, or with its
// words `!UNAVAILABLE:No view to present from`).
const PHONE_APP = `(() => {
  window.__scans = 0;
  const plugin = {
    vaultGet: async () => ({ value: null }), vaultSet: async () => ({}), vaultDelete: async () => ({}), biometricsAvailable: async () => ({ kind: "none" }),
    keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }), getPendingShare: async () => ({ share: null }), quickAnswersTake: async () => ({ answers: [] }),
    qrScan: async () => { window.__scans++; const s = new URLSearchParams(location.search).get("scan") ?? ""; if (s.startsWith("!")) { const [code, words] = s.slice(1).split(":"); throw Object.assign(new Error(words ?? s), { code }); } return { text: s || null }; },
    addListener: () => ({ remove() {} }),
  };
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin };
})();`;
const buttons = `[...document.querySelectorAll('.gate .gc button')].map((b) => b.textContent.trim())`;
const pressed = (words) => `(() => { const b = [...document.querySelectorAll('.gate .gc button')].find((b) => b.textContent.trim() === ${JSON.stringify(words)}); b?.click(); return !!b; })()`;

test("the phone app: the code is scanned first, the field a press away and ready to type in, and no state is a dead end", async (t) => {
  const app = await openApp({ gate: true, width: 390, height: 844, signal: t.signal });
  const open = (q, size = {}) => app.page(`http://127.0.0.1:${app.port}/${q}`, { script: PHONE_APP, ...size });
  try {
    step("scan first: where the code is, and no field yet");
    const page = await open("");
    try {
      await page.until(`!!document.querySelector('.gate form')`, 30_000);
      assert.match(await page.run(`document.querySelector('.gate h1').textContent`), /^Pair this /);
      assert.deepEqual(await page.run(`[...document.querySelectorAll('#si-h b')].map((b) => b.textContent)`), ["Settings", "Devices", "Pair a device"], "the way there as those screens name it");
      assert.deepEqual(await page.run(buttons), ["Scan QR code", "Use a pairing link"]);
      assert.equal(await page.run(`document.querySelector('.gate input')`), null);
      // No WebGL in this Chrome: the flat capsule, and no canvas of a drawing lost before it showing under it.
      await page.until(`document.querySelector('.gate .gcp').dataset.how === 'flat'`);
      assert.deepEqual(await page.run(`['canvas', '.gcf'].map((s) => getComputedStyle(document.querySelector('.gate .gcp > ' + s)).visibility)`), ["hidden", "visible"]);

      step("a scan given up says nothing");
      await page.run(pressed("Scan QR code"));
      await page.until(`window.__scans === 1`);
      assert.equal(await page.run(`document.querySelector('.gate .si-n')`), null);

      step("the field: focused in the same press, so the keys come with it; and a scan from there");
      assert.equal(await page.run(`(${pressed("Use a pairing link")}, document.activeElement === document.querySelector('.gate input'))`), true);
      assert.deepEqual(await page.run(buttons), ["Continue", "Scan QR code"]);
      assert.equal(await page.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-h");
      assert.ok(await page.run(submit(".gate form", "input", "127.0.0.1:1")));
      await page.until(`document.querySelector('.gate #si-e')?.textContent === 'No answer. Check that Pill is open on your other device.'`, 20_000);
      assert.equal(await page.run(`document.querySelector('.gate input').value`), "127.0.0.1:1");
      await page.run(pressed("Scan QR code"));
      await page.until(`window.__scans === 2 && !document.querySelector('.gate #si-e')`);
      assert.equal(await page.run(`document.querySelector('.gate input').value`), "127.0.0.1:1", "a scan given up comes back to the field as it was");
      assert.equal(await page.run(`document.querySelector('.gate #si-e')`), null, "what was wrong with an address is not said of the code");

      step("no scan while an address is asked: its late answer would land on the scan");
      await page.run(`(() => { const f = window.fetch; window.fetch = (u, o) => String(u?.url ?? u).endsWith('/pill.json') ? new Promise((r) => { window.__answer = () => { window.fetch = f; r(new Response('', { status: 404 })); }; }) : f(u, o); return true; })()`);
      const off = `[...document.querySelectorAll('.gate .gc button')].map((b) => b.disabled)`;
      assert.ok(await page.run(submit(".gate form", "input", "127.0.0.1:1")));
      await page.until(`!!window.__answer && document.querySelector('.gate button[aria-busy=true]')?.textContent.trim() === 'Connecting'`);
      assert.deepEqual(await page.run(off), [true, true]);
      await page.run(pressed("Scan QR code"));
      assert.equal(await page.run(`window.__scans`), 2, "a press then opens no camera");
      await page.run(`(window.__answer(), true)`);
      await page.until(`document.querySelector('.gate #si-e')?.textContent === 'No Pill at this address.'`);
      assert.deepEqual(await page.run(off), [false, false], "answered, both are there again");
    } finally {
      await page.close();
    }

    step("a camera it may not use: said, with both ways still there and the link offered first; with no camera, the field at once");
    const denied = await open("?scan=!DENIED");
    try {
      await denied.until(`!!document.querySelector('.gate form')`, 30_000);
      await denied.run(pressed("Scan QR code"));
      await denied.until(`/^Pill can't use the camera/.test(document.querySelector('.gate .si-n[role=status]')?.textContent ?? '')`);
      assert.deepEqual(await denied.run(buttons), ["Scan QR code", "Use a pairing link"]);
      assert.equal(await denied.run(`document.querySelector('.gate .gc .btn.pri').textContent.trim()`), "Use a pairing link");
    } finally {
      await denied.close();
    }
    const none = await open("?scan=!UNAVAILABLE");
    try {
      await none.until(`!!document.querySelector('.gate form')`, 30_000);
      await none.run(pressed("Scan QR code"));
      await none.until(`!!document.querySelector('.gate input') && /no camera/.test(document.querySelector('.gate .si-n')?.textContent ?? '')`);
      assert.deepEqual(await none.run(buttons), ["Continue"], "no scan offered with nothing to scan with");
    } finally {
      await none.close();
    }
    // iOS, with no view in a window to open the scanner from: a moment's trouble, not a phone with no camera.
    const moment = await open("?scan=!UNAVAILABLE:No%20view%20to%20present%20from");
    try {
      await moment.until(`!!document.querySelector('.gate form')`, 30_000);
      await moment.run(pressed("Scan QR code"));
      await moment.until(`/^Couldn't open the camera\\. Try again/.test(document.querySelector('.gate .si-n')?.textContent ?? '')`);
      assert.deepEqual(await moment.run(buttons), ["Scan QR code", "Use a pairing link"], "Scan stays, to try again");
    } finally {
      await moment.close();
    }

    step("a scanned link whose hub is not reached: Retry, and Cancel back to the start, with nothing kept");
    // (Not this machine's own address: on a phone that is a link that only works where it was made, said as such.)
    const link = `https://pill.invalid/#k=hpk_0123456789abcdef0123&t=pt_scanned`;
    const lost = await open(`?scan=${encodeURIComponent(link)}`);
    try {
      await lost.until(`!!document.querySelector('.gate form')`, 30_000);
      await lost.run(pressed("Scan QR code"));
      await lost.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      assert.deepEqual(await lost.run(buttons), ["Retry", "Cancel"]);
      await lost.run(pressed("Cancel"));
      await lost.until(`!!document.querySelector('.gate form')`, 10_000);
      assert.deepEqual(await lost.run(buttons), ["Scan QR code", "Use a pairing link"]);
      assert.equal(await lost.run(`document.querySelector('.gate #si-e')`), null);
      assert.equal(await lost.run(`localStorage.getItem('pill.hub')`), null);
    } finally {
      await lost.close();
    }

    step("a phone held sideways, and a small one: no part over another, nothing past the sides");
    for (const size of [{ width: 844, height: 390 }, { width: 844, height: 390, rtl: true }, { width: 667, height: 375 }, { width: 320, height: 568 }]) {
      const short = await open("", size);
      try {
        await short.until(`!!document.querySelector('.gate form')`, 30_000);
        if (size.rtl) await short.run(`(document.documentElement.dir = 'rtl', true)`);
        for (const typing of [false, true]) {
          if (typing) await short.run(pressed("Use a pairing link"));
          const m = await short.run(`(() => { const r = (s) => { const b = document.querySelector(s).getBoundingClientRect(); return { l: b.left, t: b.top, r: b.right, b: b.bottom }; }; return { mark: r('.gate .wmk'), words: r('.gate .si-w'), acts: r('.gate .si-a'), first: Math.min(...[...document.querySelectorAll('.gate .si-a > *')].map((e) => e.getBoundingClientRect().top)), foot: r('.gate .gft'), links: [...document.querySelectorAll('.gate .gft a')].map((a) => a.getBoundingClientRect().top), w: innerWidth }; })()`);
          const at = `${size.width}x${size.height}${size.rtl ? ", right to left" : ""}${typing ? ", the field" : ""}: ${JSON.stringify(m)}`;
          assert.ok(m.words.b <= Math.min(m.acts.t, m.first) + 0.5 && m.acts.b <= m.foot.t + 0.5, `words, actions, foot, in that order (${at})`);
          assert.ok(m.words.t >= m.mark.b || m.words.l >= m.mark.r || m.words.r <= m.mark.l, `the words clear of the lockup (${at})`);
          assert.ok(m.acts.l >= 0 && m.acts.r <= m.w, `inside the window (${at})`);
          // The foot's links on one row: a second one takes the room the capsule stands in on the smallest phone.
          assert.ok(m.links.length > 1 && m.links.every((t) => Math.abs(t - m.links[0]) < 0.5), `the foot's links on one row (${at})`);
          if (size.width === 320 && !typing) await short.until(`(() => { const c = document.querySelector('.gate .gcp'); return !!c.dataset.how && !c.hasAttribute('data-none') && getComputedStyle(c).visibility === 'visible' && c.clientHeight >= 132; })()`, 10_000);
        }
      } finally {
        await short.close();
      }
    }
  } finally {
    await app.close();
  }
});

/** A pairing link through `relay`, for a hub that is not there: a key, and the hub id it gives (sha256, 20 bytes, base32). */
const relayLink = (relay) => {
  const key = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const id = createHash("sha256").update("pill-link/v1/hub-id").update(key).digest().subarray(0, 20);
  const bits = [...id].map((b) => b.toString(2).padStart(8, "0")).join("");
  const hub = bits.match(/.{5}/g).map((b) => "abcdefghijklmnopqrstuvwxyz234567"[parseInt(b, 2)]).join("");
  return `${relay}/pair/${hub}#k=${key.toString("base64url")}&t=pd_x`;
};
// Every socket the page opens, every button a click reaches and when it was pressed, and when the relay's question came.
const HEARD = `(() => {
  window.__dials = []; window.__clicks = []; window.__asked = 0;
  window.WebSocket = class extends window.WebSocket { constructor(u, p) { super(u, p); window.__dials.push(String(u)); } };
  addEventListener("click", (e) => window.__clicks.push({ on: e.target.closest?.("button")?.textContent.trim() ?? "", at: e.timeStamp, real: e.isTrusted }), true);
  new MutationObserver(() => { if (!window.__asked && document.querySelector("[data-relay-confirm]")) window.__asked = performance.now(); }).observe(document, { childList: true, subtree: true });
})();`;

test("the phone app: a second tap where Continue was confirms no relay unread, and a later one does", async (t) => {
  const app = await openApp({ gate: true, width: 390, height: 844, signal: t.signal });
  const tap = async ({ x, y }) => {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PHONE_APP + HEARD });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [width, height] of [[390, 844], [320, 568]]) {
      step(`${width} x ${height}: two taps at Continue's centre`);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true });
      let at;
      // The second tap has to land within the guard to say anything of it: on a busy machine it may come late, and the
      // two are tapped again.
      for (let tries = 1; ; tries++) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?try=${width}-${tries}` });
        await app.until(`location.search === '?try=${width}-${tries}' && !!document.querySelector('.gate form')`, 30_000);
        await app.run(pressed("Use a pairing link"));
        await app.run(`(() => { const i = document.querySelector('.gate input'); i.value = ${JSON.stringify(relayLink("http://127.0.0.1:1"))}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        at = await app.run(`(() => { const r = document.querySelector('.gate button[type=submit]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
        await app.run(`(window.__clicks.length = 0, true)`);
        await tap(at);
        await app.until(`window.__asked > 0`);
        await tap(at);
        await app.until(`window.__clicks.length === 2`);
        const [first, second] = await app.run(`window.__clicks`);
        assert.deepEqual([first.on, second.on], ["Continue", "Connect"], "Connect stands where Continue did");
        assert.ok(first.real && second.real, "taps, not scripted clicks");
        if (second.at - (await app.run(`window.__asked`)) < 450) break;
        assert.ok(tries < 5, "no second tap landed in time");
      }
      await new Promise((r) => setTimeout(r, 700));
      assert.equal(await app.run(`document.querySelector('[data-relay]')?.textContent`), "http://127.0.0.1:1", "the question is still up");
      assert.deepEqual(await app.run(`window.__dials`), [], "nothing dialled");
      assert.equal(await app.run(`document.activeElement === document.querySelector('[data-relay-confirm]')`), true, "focus on the question, not on Connect");

      step(`${width} x ${height}: read, then Connect`);
      await tap(at);
      await app.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      const dials = await app.run(`window.__dials`);
      assert.ok(dials.length > 0 && dials.every((u) => u.startsWith("ws://127.0.0.1:1/")), `the relay it names was dialled, and no other: ${JSON.stringify(dials)}`);
    }
  } finally {
    await app.close();
  }
});
