// Snippets and unsent drafts carried between two devices of the member's by a real hub (`draftSync.ts`,
// `thread/slash/snippets.ts`, `composerSync.ts`), in Chrome: typed on one, it is in the other's composer and its sidebar;
// a word an input method composes there is never touched; sent on one, it is gone from the other, a reload of both
// included; a snippet saved from one's modal is in the other's `/` list. And on a hub that does not offer them, none of
// it is sent. Every rule and clock is held in `draft-sync.test.mjs` and `snippet-sync.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, evalInSession } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;

async function appOn(t, features) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    return await openApp({ signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const openThread = (id) => `(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`;
const at = (title) => `document.querySelector('#th-title')?.textContent === ${J(title)} && !!document.querySelector('#msg')`;
const words = `(document.querySelector('#msg')?.value ?? null)`;
const type = (text) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** Typed at the caret by a keyboard, in an emptied field: what opens the `/` list (words set by the page do not). */
const keyed = async (p, text) => (await p.run(type("")), await p.send("Input.insertText", { text }));
/** A second device: a browser context of its own, with nothing of the first's, on the same hub. */
async function device(app) {
  const { browserContextId } = await app.cdp("Target.createBrowserContext", {});
  const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank", browserContextId });
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false }, sessionId);
  await app.cdp("Page.enable", {}, sessionId);
  await app.cdp("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
  await app.cdp("Page.navigate", { url: `http://127.0.0.1:${app.port}/` }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(app.cdp, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await sleep(50);
    }
  };
  return { run, until, send: (method, params) => app.cdp(method, params, sessionId), close: () => app.cdp("Target.disposeBrowserContext", { browserContextId }) };
}
const spy = `(() => { const p = __pill.the(); const o = p.send.bind(p); window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;
const sent = (prefix) => `window.__sent.filter(([n]) => n.startsWith(${J(prefix)}))`;
const ready = `typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true`;
const marked = (id) => `!!document.querySelector('.col li[data-thread-id=${J(id)}] .dft')`;

test("typed on one device, in the other's composer; sent there, gone from both", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, "synced_drafts,synced_snippets,composer_superpowers,sent_paste_chips");
  try {
    const made = (title) => madeId(cmd(app.hub, "thread.create", { title, harness: "claude-code", model: "Opus 5.5" }));
    const A = made("Shared draft");
    const B = made("Another thread");
    for (const id of [A, B]) cmd(app.hub, "thread.send", { thread: id, text: "Hello" });
    const other = await device(app);
    await other.until(ready, 60_000);
    await app.until(ready, 30_000);
    for (const p of [app, other]) await p.run(spy);

    step("typed here, there in the sidebar and in the composer as it is opened");
    await app.run(openThread(A));
    await app.until(at("Shared draft"), 20_000);
    await other.run(openThread(B));
    await other.until(at("Another thread"), 20_000);
    await app.run(type("From the first device"));
    await other.until(marked(A), 10_000);
    await other.run(openThread(A));
    await other.until(at("Shared draft"), 20_000);
    await other.until(`${words} === "From the first device"`, 5_000);
    await sleep(1_500);
    assert.equal(await other.run(`${sent("composer_draft.")}.length`), 0, "taken in, never said back");
    const [name, put] = await app.run(`${sent("composer_draft.")}.at(-1)`);
    assert.equal(name, "composer_draft.put");
    assert.deepEqual([put.target, put.words], [A, "From the first device"]);

    step("changed there, here in place, with both on screen");
    await other.run(type("From the second device"));
    await app.until(`${words} === "From the second device"`, 8_000);

    step("changed there while a run of it is selected here: here in place, whole, and nothing said back");
    await sleep(1_600);
    await app.run(`(document.querySelector('#msg').focus(), document.getSelection().selectAllChildren(document.querySelector('#msg')), true)`);
    await sleep(100);
    const puts = await app.run(`${sent("composer_draft.")}.length`);
    await other.run(type("From the second device, and more"));
    await app.until(`${words} === "From the second device, and more"`, 8_000);
    await sleep(1_500);
    assert.deepEqual([await app.run(words), await other.run(words)], ["From the second device, and more", "From the second device, and more"]);
    assert.equal(await app.run(`${sent("composer_draft.")}.length`), puts);

    step("a word being composed here is not touched by what is typed there, and stands once it is in");
    await sleep(1_600);
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await app.send("Input.imeSetComposition", { text: "にほ", selectionStart: 2, selectionEnd: 2 });
    await sleep(100);
    // As drawn: the field's `value` takes a composed word only once it is in.
    const drawn = `document.querySelector('#msg').textContent`;
    const composing = await app.run(drawn);
    assert.ok(composing.includes("にほ"), composing);
    await other.run(type("Typed meanwhile"));
    await sleep(4_000);
    assert.equal(await app.run(drawn), composing);
    await app.send("Input.insertText", { text: "日本" });
    await app.until(`${words}.includes("日本")`, 3_000);
    const after = await app.run(words);
    assert.ok(!after.includes("Typed meanwhile"));
    await other.until(`${words} === ${J(after)}`, 10_000);

    step("a long paste here is its chip there, and goes from there whole");
    await app.run(type("The log: "));
    await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); const d = new DataTransfer(); d.setData('text/plain', Array.from({ length: 45 }, (_, i) => 'pasted line ' + i).join('\\n')); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    const chip = await app.until(`(${words}.match(/\\[\\[pill:paste:[a-z0-9_]+\\]\\]/) ?? [])[0]`, 5_000);
    await other.until(`${words}.includes(${J(chip)})`, 10_000);
    await other.until(`document.querySelector('#msg').textContent.includes('45 lines')`, 5_000);

    step("sent there with its draft said; gone here, and still gone after both are loaded again");
    await other.run(`document.querySelector('.comp .snd').click()`);
    await other.until(`${words} === ""`, 5_000);
    const [, message] = await other.run(`window.__sent.filter(([n]) => /^thread\\.(send|steer)$/.test(n)).at(-1)`);
    assert.equal(message.draft.target, A);
    assert.ok(message.draft.client_updated_at > 0);
    assert.ok(message.text.includes("pasted line 0\n") && message.text.includes("pasted line 44") && !message.text.includes("[[pill:paste:"), message.text);
    await app.until(`${words} === ""`, 8_000);
    await app.until(`!(${marked(A)})`, 5_000);
    await sleep(4_000);
    assert.equal(await other.run(`${sent("composer_draft.clear")}.length`), 0, "the message let it go");
    for (const p of [app, other]) {
      await p.run(`(location.reload(), true)`).catch(() => {});
      await sleep(500);
      await p.until(ready, 60_000);
      await p.run(openThread(A));
      await p.until(at("Shared draft"), 20_000);
    }
    await sleep(2_000);
    assert.deepEqual([await app.run(words), await other.run(words)], ["", ""]);

    step("a snippet saved in one's modal is in the other's / list");
    await keyed(app, "Ship it on Friday /snip");
    await app.until(`[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]:not([hidden]) .sli-t')][0]?.textContent === 'Save draft as snippet'`, 10_000);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 10_000);
    await app.run(`(() => { const i = document.querySelector('.snp-sheet .snp-slugf input'); i.focus(); i.value = 'friday'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`(document.querySelector('.snp-sheet .snp-save').click(), true)`);
    await app.until(`!!document.querySelector('.snp-sheet .snp-row')`, 5_000);
    await sleep(1_000);
    assert.equal(await app.run(`document.querySelectorAll('.snp-sheet .snp-row').length`), 1, "one, as the hub's own takes its place");
    await keyed(other, "/fri");
    await other.until(`[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]:not([hidden]) .sli-s')].some((s) => s.textContent === '/friday')`, 10_000);
    await other.close();

    step("a snippet refused at once: back in its form, said by its slug alone; then, once the modal shows another place's: said in a toast, never back in its form there");
    const project = madeId(cmd(app.hub, "project.create", { name: "Storefront" }));
    const C = madeId(cmd(app.hub, "thread.create", { title: "In a project", project, harness: "claude-code", model: "Opus 5.5" }));
    cmd(app.hub, "thread.send", { thread: C, text: "Hello" });
    // The hub's answer to it is this test's to give.
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); p.send = (n, a, x) => (n === 'snippet.save' ? { id: 'held', answer: new Promise((r) => (window.__answer = r)) } : o(n, a, x)); return true; })()`);
    const fill = (sel, value) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.focus(); i.value = ${J(value)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const taken = `(window.__answer({ ok: false, reason: 'another snippet here answers to \`/taken\` already', rejected: { why: 'conflict' } }), (window.__answer = null), true)`;
    // The cards alone: what a screen reader was told last stays in the host, unseen, and an earlier card may be up yet.
    const toasts = `[...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')].map((t) => t.textContent.trim()).join(' | ')`;
    await app.run(`(document.querySelector('.snp-sheet .snp-new').click(), true)`);
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 5_000);
    await fill(".snp-sheet .snp-b", "Refused at once");
    await fill(".snp-sheet .snp-slugf input", "taken");
    await app.run(`(document.querySelector('.snp-sheet .snp-save').click(), true)`);
    await app.until(`typeof window.__answer === 'function'`, 5_000);
    await app.run(taken);
    await app.until(`document.querySelector('.snp-sheet .snp-slugf [role=alert]')?.textContent === 'Taken'`, 5_000);
    await sleep(400);
    const form = await app.run(`(() => { const q = (s) => document.querySelector('.snp-sheet ' + s); return { toasts: ${toasts}, at: document.activeElement === q('.snp-slugf input'), slug: q('.snp-slugf input').getAttribute('aria-invalid'), says: document.getElementById(q('.snp-slugf input').getAttribute('aria-describedby'))?.textContent, prompt: q('.snp-b').getAttribute('aria-invalid'), state: q('.snp-comp').dataset.state ?? null, foot: q('.snp-why')?.textContent ?? null }; })()`);
    assert.ok(!form.toasts.includes("/taken"), `never said saved over why it is not: ${form.toasts}`);
    assert.deepEqual({ ...form, toasts: "" }, { toasts: "", at: true, slug: "true", says: "Taken", prompt: null, state: null, foot: null });
    // Said until the slug is changed, whatever else is.
    await fill(".snp-sheet .snp-title input", "Refused");
    assert.equal(await app.run(`document.querySelector('.snp-sheet .snp-slugf [role=alert]')?.textContent`), "Taken");
    await fill(".snp-sheet .snp-slugf input", "free");
    await app.until(`!document.querySelector('.snp-sheet .snp-slugf [role=alert]')`, 5_000);
    // Refused for what is wrong with nothing in the form: said at its foot, Save pressed again from where the focus is.
    await app.run(`(document.querySelector('.snp-sheet .snp-save').click(), true)`);
    await app.until(`typeof window.__answer === 'function'`, 5_000);
    await app.run(`(window.__answer({ ok: false, reason: 'at most 500 snippets are kept in one place: remove one first', rejected: { why: 'invalid' } }), (window.__answer = null), true)`);
    await app.until(`document.querySelector('.snp-sheet .snp-why')?.textContent === 'Snippet limit reached'`, 5_000);
    await app.until(`document.activeElement === document.querySelector('.snp-sheet .snp-save')`, 2_000);
    assert.deepEqual(await app.run(`[document.querySelector('.snp-sheet .snp-b').getAttribute('aria-invalid'), document.querySelector('.snp-sheet .snp-comp').dataset.state ?? null]`), [null, null]);
    await app.run(`(document.querySelector('.snp-sheet .snp-cancel').click(), true)`);
    await app.until(`document.querySelectorAll('.snp-sheet .snp-row').length === 2`, 5_000);
    // Back in the list it is said not to be synced; its form, opened again, says why. The one beside it says neither.
    const row = (refused) => `[...document.querySelectorAll('.snp-sheet .snp-row')].find((r) => (r.querySelector('.snp-t').textContent === 'Refused') === ${refused})`;
    for (const [refused, token, why] of [[true, "Not synced", "Snippet limit reached"], [false, null, null]]) {
      assert.equal(await app.run(`${row(refused)}.querySelector('.snp-ns')?.textContent ?? null`), token);
      await app.run(`(${row(refused)}.querySelector('.snp-ed').click(), true)`);
      await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 5_000);
      await app.until(`document.activeElement === document.querySelector('.snp-sheet .snp-title input')`, 2_000);
      assert.deepEqual(await app.run(`['.snp-why', '.snp-slugf [role=alert]'].map((s) => document.querySelector('.snp-sheet ' + s)?.textContent ?? null)`), [why, null]);
      await app.run(`(document.querySelector('.snp-sheet .snp-cancel').click(), true)`);
      await app.until(`document.querySelectorAll('.snp-sheet .snp-row').length === 2`, 5_000);
    }
    await app.run(`(${row(true)}.querySelector('.snp-rm').click(), true)`);
    await app.until(`document.querySelectorAll('.snp-sheet .snp-row').length === 1`, 5_000);

    await app.run(`(document.querySelector('.snp-sheet .snp-new').click(), true)`);
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 5_000);
    await fill(".snp-sheet .snp-b", "Kept at Home");
    await fill(".snp-sheet .snp-slugf input", "taken");
    await app.run(`(document.querySelector('.snp-sheet .snp-save').click(), true)`);
    await app.until(`typeof window.__answer === 'function' && document.querySelectorAll('.snp-sheet .snp-row').length === 2`, 5_000);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(C)} } }), true)`);
    await app.until(at("In a project"), 20_000);
    await app.run(taken);
    await app.until(`${toasts}.includes('Snippet not synced')`, 5_000);
    assert.ok(!(await app.run(toasts)).includes("/taken"), "in the place of the word that it was saved");
    await sleep(4_000);
    assert.ok((await app.run(toasts)).includes("Slug taken · Kept at Home"), "why first, and long enough to be read");
    assert.equal(await app.run(`!!document.querySelector('.snp-sheet .snp-b')`), false);
    assert.equal(await app.run(`localStorage.getItem(${J(`pill:snippets:${project}`)})`), null, "nothing of it in the project");
  } finally {
    await app.close();
  }
});

test("on a hub that offers neither: nothing of a draft or a snippet is sent, nor kept beside them", { timeout: 180_000 }, async (t) => {
  const app = await appOn(t, "composer_superpowers,-synced_drafts,-synced_snippets");
  try {
    const A = madeId(cmd(app.hub, "thread.create", { title: "Kept here", harness: "claude-code", model: "Opus 5.5" }));
    cmd(app.hub, "thread.send", { thread: A, text: "Hello" });
    await app.until(ready, 30_000);
    await app.run(spy);
    await app.run(openThread(A));
    await app.until(at("Kept here"), 20_000);
    await app.run(type("Only here"));
    await sleep(1_500);
    assert.equal(await app.run(`localStorage.getItem(${J(`pill:draft:${A}`)})`), "Only here");
    await app.run(`document.querySelector('.comp .snd').click()`);
    await app.until(`${words} === ""`, 5_000);
    await sleep(4_000);
    const messages = await app.run(sent("thread.s"));
    assert.ok(messages.some(([n, a]) => /^thread\.(send|steer)$/.test(n) && a.text === "Only here"));
    assert.ok(messages.every(([, a]) => !("draft" in a)));
    assert.equal(await app.run(`window.__sent.filter(([n]) => /^(composer_draft|snippet)\\./.test(n)).length`), 0);
    assert.deepEqual(await app.run(`Object.keys(localStorage).filter((k) => /^pill:(draftsync|snippets-hub)/.test(k))`), []);
  } finally {
    await app.close();
  }
});
