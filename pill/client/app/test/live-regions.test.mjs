// What is said to a screen reader goes through the app's one announcer, outside the rail, the column and every control,
// against a real hub. ui-sdk's modal makes the page behind it inert but keeps each live region and its ancestors live
// (so what they say is still heard), and never makes a control inside a live region inert. So: the rail and the column
// hold no live region and go inert whole behind a modal, a control drawn into them while it is open is inert too, the
// composer's setup button goes inert with the page, the update's toast stands over it in the top layer, and what each
// says is still heard.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

/** What ui-sdk keeps live behind a modal (`@ui-sdk/core` popups/modal.js `liveRegions`). */
const LIVE = '[aria-live]:not([aria-live="off"]),[role="status"],[role="alert"],[role="log"],output';
/** The live regions inside what matches `sel`, as a little of each one's HTML. */
const liveIn = (sel) => `[...document.querySelectorAll(${J(sel)})].flatMap((c) => [...c.querySelectorAll(${J(LIVE)})]).map((e) => e.outerHTML.slice(0, 120))`;
const inert = (el) => `!!(${el})?.closest('[inert]')`;
const POLITE = `(document.querySelector('[data-announcer=polite]')?.textContent ?? '')`;

// The modal: the search palette (a ui-sdk Dialog). The model picker is no modal on the desktop (spec 5.4: a popover
// that keeps the focus and leaves the page live), so it is checked for the opposite below.
const DLG = ".pal";
const chip = `document.querySelector('.comp .u-mp-chip')`;
const isOpen = `!!document.querySelector(${J(DLG)})`;
/** A key pressed and let go, as the keyboard sends it. */
const key = async (app, name, code) => {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: name, code: name, windowsVirtualKeyCode: code });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: name, code: name, windowsVirtualKeyCode: code });
};
/** A key pressed on an element, focused first. */
const KEY = (el, k, mods = {}) => `(() => { const el = ${el}; if (!el) return false; el.focus(); el.dispatchEvent(new KeyboardEvent('keydown', { ...${J({ key: k, ...mods })}, bubbles: true, cancelable: true })); return true; })()`;

test("behind an open modal the rail and the column go inert whole, the update's toast stands over it, and the announcer still speaks", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    for (const name of ["Live regions A", "Live regions B"]) cmd(app.hub, "project.create", { name });
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!${chip} && document.querySelectorAll('.rail button[data-project]').length >= 2`, 20_000);

    step("the announcer is there from the first paint, outside the rail and the column, which hold no live region");
    assert.deepEqual(
      await app.run(`(() => { const a = document.querySelector('[data-announcer]'); return { polite: !!a.querySelector('[data-announcer=polite][role=status][aria-live=polite]'), urgent: !!a.querySelector('[data-announcer=urgent][role=alert]'), inside: !!a.closest('.col, .rail, .th, .main') }; })()`),
      { polite: true, urgent: true, inside: false },
    );
    assert.deepEqual(await app.run(liveIn(".col, .rail")), [], "no live region in the rail or the column");

    step("a project moved by Alt+Down in the rail is said by the announcer");
    const first = await app.run(`document.querySelector('.rail button[data-project]').textContent.trim() || document.querySelector('.rail button[data-project]').getAttribute('aria-label')`);
    assert.ok(await app.run(KEY(`document.querySelector('.rail button[data-project]')`, "ArrowDown", { altKey: true })));
    await app.until(`/ moved to 2 of \\d+$/.test(${POLITE})`, 5_000).catch(async () => assert.fail(`the rail's move is said: ${J(await app.run(POLITE))} (first ${J(first)})`));
    assert.deepEqual(await app.run(liveIn(".rail")), [], "still no live region in the rail");

    step("the desktop model picker open: a popover, so nothing behind it goes inert");
    await app.run(`${chip}.click()`);
    await app.until(`!!document.querySelector('.u-mp .u-mp-q')`, 15_000);
    assert.deepEqual(await app.run(`['.col', '.rail', '.th, .main'].map((s) => !!document.querySelector(s)?.closest('[inert]'))`), [false, false, false], "the page behind the model picker stays live");
    await key(app, "Escape", 27);
    await app.until(`!document.querySelector('.u-mp')`, 5_000);

    step("a modal open: .col and .rail are inert themselves, the announcer is not");
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(isOpen, 15_000);
    await app.until(`${inert(`document.querySelector('.col')`)} && ${inert(`document.querySelector('.rail')`)}`, 5_000).catch(async () =>
      assert.fail(`the rail and the column are inert: ${J(await app.run(`['.col', '.rail'].map((s) => [s, !!document.querySelector(s)?.closest('[inert]')])`))}, live in them ${J(await app.run(liveIn(".col, .rail")))}`),
    );
    assert.equal(await app.run(inert(`document.querySelector('[data-announcer]')`)), false, "the announcer stays live");

    step("a control drawn into the column or the rail while the modal is open is inert too");
    const drawn = await app.run(`(() => {
      const into = (sel) => { const b = document.createElement('button'); b.type = 'button'; b.className = 'lr-late'; b.textContent = 'Late'; document.querySelector(sel).append(b); return !!b.closest('[inert]'); };
      const r = { col: into('.col section') , rail: into('.rail') };
      document.querySelectorAll('.lr-late').forEach((b) => b.remove());
      return r;
    })()`);
    assert.deepEqual(drawn, { col: true, rail: true });

    step("an update offered while the modal is open: a toast in the top layer, no live region of its own, said by the announcer");
    await app.run(`__pill.showUpdate("9.9.9")`);
    await app.until(`document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] button').length === 2`, 5_000);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]').closest('[aria-live]:not([aria-live=off]), [role=status], [role=alert], [role=log], output')`), false, "the toast is no live region");
    assert.equal(await app.run(`document.querySelector('.u-toasts').matches(':popover-open')`), true, "raised into the top layer, over the modal");
    await app.until(`${POLITE} === 'Update ready'`, 5_000);

    step("closed: the page is live again");
    await key(app, "Escape", 27);
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`!${inert(`document.querySelector('.col')`)} && !${inert(`document.querySelector('.rail')`)} && !${inert(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update] button')`)}`, 5_000);
    await app.run(`__pill.showUpdate(null)`);
  } finally {
    await app.close();
  }
});

test("P1-3: a toast host already on the page stays live under a ui-sdk modal: a toast raised over it is pressed and said", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!${chip}`, 20_000);

    step("the host put on the page by a first toast, which goes");
    await app.run(`(__pill.toast("First"), true)`);
    await app.until(`!!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
    await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 10_000);

    step("a ui-sdk modal opened after it (the search palette; the desktop model picker is a popover): the page behind is inert, the toasts are not");
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(`${isOpen} && ${inert(`document.querySelector('.col')`)}`, 15_000);
    assert.equal(await app.run(inert(`document.querySelector('.u-toasts')`)), false, "the toast host is never inert under a modal");

    step("a toast raised over the modal: drawn on top, its action pressed by a real click, its words said");
    await app.run(`(window.__pressed = 0, __pill.toast({ id: "over-modal", text: "Raised over the modal", action: { label: "Undo", run: () => window.__pressed++ } }), true)`);
    const A = `document.querySelector('.u-toast-item[data-toast="over-modal"]:not([data-leaving]) .u-toast-a')`;
    await app.until(`!!${A} && !${A}.closest('[inert]') && !document.querySelector('.u-toast-item[data-toast="over-modal"]').dataset.entering && !document.querySelector('.u-toast-item[data-toast="over-modal"]').getAnimations().length`, 5_000);
    await app.until(`document.querySelector('.u-toasts [role=status][aria-live=polite]')?.textContent === 'Raised over the modal'`, 5_000);
    const at = await app.run(`(() => { const r = ${A}.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return { x, y, top: ${A}.contains(document.elementFromPoint(x, y)) }; })()`);
    assert.equal(at.top, true, `the action is the topmost thing at its own centre: ${J(at)}`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    await app.until(`window.__pressed === 1`, 5_000);

    step("Escape with the focus in the page closes the modal, never a toast");
    // A toast that goes by itself (Escape would take one; it skips one that stays), so the page's Escape is tested.
    await app.run(`(__pill.toast({ id: "stays", text: "Still here", duration: 30_000 }), true)`);
    // The real click above left the focus on the toast's action: put back in the modal, settled, before the key, so the
    // Escape is the page's and never races the toast's own (#22347).
    await app.run(`(() => { document.activeElement?.blur?.(); const f = document.querySelector(${J(`${DLG} input, ${DLG} textarea, ${DLG} [tabindex]`)}) ?? document.querySelector(${J(DLG)}); f?.focus?.({ preventScroll: true }); return true; })()`);
    await app.until(`!!document.activeElement && !document.activeElement.closest('.u-toasts') && !!document.activeElement.closest(${J(DLG)})`, 5_000);
    await key(app, "Escape", 27);
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item[data-toast="stays"]:not([data-leaving])')`), true);
  } finally {
    await app.close();
  }
});

test("the composer's setup notice is said by the announcer, and its button is no live region's and goes inert behind a modal", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    // The stand-in gives even a bare workspace a sign-in (demo/run.mjs): taken off, so nothing can run a Home thread
    // yet and the hub says so (as start.test.mjs does). The welcome, seen already, stays shut.
    for (const a of rows(app.hub, "account")) assert.ok(cmd(app.hub, "account.remove", { account: a.name }).ok);
    await app.until(`(__pill.the().list({ kind: 'account' }) ?? ['unread']).length === 0`, 15_000);
    await app.run(`localStorage.setItem('pill.welcome-seen', '1')`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    let setup;
    for (const end = Date.now() + 15_000; Date.now() < end; await new Promise((r) => setTimeout(r, 200))) {
      setup = (await app.run(`__pill.the().read('hub.status', {})`))?.setup;
      if (setup?.ready === false) break;
    }
    assert.equal(setup?.ready, false, `a bare workspace with no account is not set up: ${J(setup)}`);
    // The composer reads the same when the accounts change: given a moment to.
    await new Promise((r) => setTimeout(r, 500));
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Plan my week') : (t.value = 'Plan my week')); t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); return true; })()`);
    const banner = await app.until(`document.querySelector('.sub-setup span')?.textContent`, 15_000);
    assert.match(banner, /^Connect (a harness|a provider or account|a harness and a provider or account) to run this$/);

    step("said by the announcer; the banner and its button are in no live region");
    await app.until(`${POLITE} === ${J(banner)}`, 5_000);
    assert.equal(await app.run(`!!document.querySelector('.sub-setup .btn').closest(${J(LIVE)})`), false, "the button is no live region's");
    assert.deepEqual(await app.run(liveIn(".sub-setup")), []);

    step("behind a modal (the search palette), the button is inert; closed, it is live again");
    // Its button no longer opens a modal (the system window is retired, UNIFIED_SPEC 7.12), and the composer's model
    // picker is a popover on the desktop (spec 5.4, above), never the `.pal` modal: the search palette is the modal it
    // goes inert behind, as in P1-3.
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(isOpen, 15_000);
    await app.until(inert(`document.querySelector('.sub-setup .btn')`), 5_000).catch(() => assert.fail("the setup button is inert behind the modal"));
    await key(app, "Escape", 27);
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`!${inert(`document.querySelector('.sub-setup .btn')`)}`, 5_000);

    step("its button opens Settings at Models (where Harnesses went), and Back returns to the composer");
    await app.run(`document.querySelector('.sub-setup .btn').click()`);
    await app.until(`location.hash === '#/settings/models' && document.querySelector('.us-page #us-t')?.textContent === 'Models'`, 15_000);
    // The sidebar header's Back: with somewhere to go back to, the list of areas has no Back of its own beside it.
    await app.run(`document.querySelector('header.sh .sh-back').click()`);
    await app.until(`!document.querySelector('.us-page') && !location.hash.startsWith('#/settings') && !!document.querySelector('#msg')`, 15_000);
  } finally {
    await app.close();
  }
});

const URGENT = `(document.querySelector('[data-announcer=urgent]')?.textContent ?? '')`;

test("#7826 N1: the composer holds no live region, so a setup banner drawn into it while a modal is open is inert, and still said", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    // As above: no sign-in, so a Home send is refused with the setup banner.
    for (const a of rows(app.hub, "account")) assert.ok(cmd(app.hub, "account.remove", { account: a.name }).ok);
    await app.until(`(__pill.the().list({ kind: 'account' }) ?? ['unread']).length === 0`, 15_000);
    await app.run(`localStorage.setItem('pill.welcome-seen', '1')`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    let setup;
    for (const end = Date.now() + 15_000; Date.now() < end; await new Promise((r) => setTimeout(r, 200))) {
      setup = (await app.run(`__pill.the().read('hub.status', {})`))?.setup;
      if (setup?.ready === false) break;
    }
    assert.equal(setup?.ready, false, `a bare workspace with no account is not set up: ${J(setup)}`);
    await new Promise((r) => setTimeout(r, 500));

    step("the trigger menu's status is drawn on the page's body, kept live as the announcer is; the composer holds no live region");
    assert.deepEqual(
      await app.run(`(() => { const s = document.querySelector('[data-announcer=trigger-menu]'); return { there: !!s, polite: s?.getAttribute('aria-live'), inside: !!s?.closest('.cmp, .th, .col, .rail, .main') }; })()`),
      { there: true, polite: "polite", inside: false },
    );
    assert.deepEqual(await app.run(liveIn(".cmp")), [], "no live region in the composer");
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Plan my week') : (t.value = 'Plan my week')); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    assert.equal(await app.run(`!!document.querySelector('.sub-setup')`), false, "no banner yet");

    step("a modal open (the search palette): the composer is inert whole");
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(isOpen, 15_000);
    await app.until(inert(`document.querySelector('.cmp')`), 5_000).catch(async () => assert.fail(`the composer is inert behind the modal; live in it ${J(await app.run(liveIn(".cmp")))}`));

    step("a send refused while the modal is open: the banner drawn then is inert, its words said by the announcer");
    await app.run(`(document.querySelector('#msg').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })), true)`);
    const banner = await app.until(`document.querySelector('.sub-setup span')?.textContent`, 15_000);
    assert.match(banner, /^Connect (a harness|a provider or account|a harness and a provider or account) to run this$/);
    assert.equal(await app.run(`!!document.querySelector(${J(DLG)})`), true, "the modal is still open");
    assert.equal(await app.run(inert(`document.querySelector('.sub-setup .btn')`)), true, "the banner's button, drawn behind the modal, is inert");
    assert.deepEqual(await app.run(liveIn(".cmp")), [], "still no live region in the composer");
    await app.until(`${POLITE} === ${J(banner)}`, 5_000);

    step("closed: the banner's button is live again");
    await key(app, "Escape", 27);
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`!${inert(`document.querySelector('.sub-setup .btn')`)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("#7826 N2: a refused icon upload is drawn in the picker with no live region and said at once by the announcer", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // A project of the demo's, its settings opened by address (as app.test.mjs reaches them from its menu).
    const project = app.world.projects[0];
    await app.until(`!!document.querySelector(${J(`.rail button[data-project="${project}"]`)})`, 20_000);
    await app.run(`(location.hash = ${J(`#/settings/projects/${project}`)}, true)`);
    const ICH = `document.querySelector('.main .pjp .ich')`;
    await app.until(`!!${ICH}`, 15_000);
    await app.run(`${ICH}.click()`);
    await app.until(`document.querySelectorAll('.pop.ik .ikc').length > 1`, 10_000);

    step("a picture that cannot be made 512 KB or less, chosen");
    // Not a picture at all, and over 512 KB: never drawn smaller, so refused here before anything is sent.
    assert.ok(await app.run(`(() => {
      const input = document.querySelector('.pop.ik input[type=file]');
      if (!input) return false;
      const dt = new DataTransfer();
      dt.items.add(new File([new Uint8Array(600 * 1024)], 'huge.png', { type: 'image/png' }));
      input.files = dt.files;
      input.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`));
    const why = await app.until(`document.querySelector('.pop.ik p.q')?.textContent.trim()`, 10_000);
    assert.match(why, /too large for an icon/);
    assert.equal(await app.run(`document.querySelector('.pop.ik p.q').getAttribute('role')`), null, "drawn with no role");
    assert.deepEqual(await app.run(liveIn(".pop.ik, .col")), [], "no live region in the picker or the column");
    await app.until(`${URGENT} === ${J(why)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("#7826 N1: the @ list's count is said from the page's body, never from a live region in the composer", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!${chip} && !!document.querySelector('#msg')`, 20_000);
    const S = `document.querySelector('[data-announcer=trigger-menu]')`;
    assert.equal(await app.run(`(() => { const s = ${S}; return !!s && !s.closest('.cmp, .th, .col, .rail, .main') && (s.parentElement === document.body || s.parentElement?.parentElement === document.body); })()`), true, "on the page's body");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await app.send("Input.insertText", { text: "@" });
    await app.until(`!!document.querySelector('.mnp .mni')`, 10_000).catch(async () => assert.fail(`the @ list opens: ${J(await app.run(`document.querySelector('#msg')?.textContent ?? document.querySelector('#msg')?.value`))}`));
    // By the list's own region, or by the app's announcer once all it can cite is read (`Composer.tsx` `citeRead`): both on the page's body.
    const said = `[${S}, document.querySelector('[data-announcer=polite]')].map((e) => e?.textContent.trim() ?? '')`;
    await app.until(`(${said}).some((w) => /^\\d+ suggestions?\\. Up and Down to choose, Enter to insert/.test(w))`, 10_000).catch(async () => assert.fail(`the count is said: ${J(await app.run(said))}`));
    assert.equal(await app.run(`!!document.querySelector('[data-announcer=polite]')?.closest('.cmp, .th, .col, .rail, .main')`), false, "the announcer stands outside every pane");
    assert.deepEqual(await app.run(liveIn(".cmp")), [], "no live region in the composer");
    await key(app, "Escape", 27);
  } finally {
    await app.close();
  }
});

/** What a modal never makes inert inside a live region: a control. */
const CONTROLS = "button, a[href], input, select, textarea, summary, [tabindex], [contenteditable], iframe, [role=button]";
/** The live regions inside what matches `sel` that hold a control, as a little of each one's HTML. */
const liveWithControls = (sel) => `[...document.querySelectorAll(${J(sel)})].flatMap((c) => [...c.querySelectorAll(${J(LIVE)})]).filter((e) => e.matches(${J(CONTROLS)}) || !!e.querySelector(${J(CONTROLS)})).map((e) => e.outerHTML.slice(0, 160))`;

test("#7826 N1 (#26079 P2-1): an open thread's pane holds no live region with a control in it, and the secret guard is said, never a live region in the composer", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const made = cmd(app.hub, "thread.create", { title: "Live regions in a thread", harness: "claude-code" });
    const thread = made.result?.output?.row?.id;
    assert.ok(thread, J(made).slice(0, 400));
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`location.hash.includes(${J(thread)}) && !!document.querySelector('.th #msg')`, 20_000);

    step("an open thread: no live region in the pane holds a control, and the composer holds none at all");
    assert.deepEqual(await app.run(liveWithControls(".th, .cmp")), [], "no control in a live region in the pane");
    assert.deepEqual(await app.run(liveIn(".cmp")), [], "no live region in the composer");

    step("a secret ask open in the thread: its card drawn, still no live region with a control");
    const raised = cmd(app.hub, "ask.raise", { thread, title: "Add the live regions key", context: "The live regions test needs a key.", parts: [{ id: "s", kind: "secret", name: "live-regions-key", what: "A key for the test" }] });
    assert.ok(raised.ok !== false, J(raised).slice(0, 400));
    let ask;
    for (const end = Date.now() + 15_000; !ask && Date.now() < end; await new Promise((r) => setTimeout(r, 150))) ask = rows(app.hub, "ask").find((a) => a.title === "Add the live regions key" && a.thread === thread);
    assert.ok(ask, "the secret ask is raised");
    await app.until(`!!__pill.the().row("ask", ${J(ask.id)})`, 15_000);
    await app.until(`!!document.querySelector('.th .um-secret-why')`, 15_000);
    assert.deepEqual(await app.run(liveWithControls(".th, .cmp")), [], "the ask's card holds no control in a live region");

    step("words that look like a secret, sent: held by the guard, which holds no live region and is said at once");
    // A full commit hash looks like a secret (asks/secretGuard.ts).
    const SHA = "3f9a2c1e7b6d4f8a0c5e2b9d1a7f3c6e8b0d4a2f";
    await app.run(`(() => { const t = document.querySelector('.th #msg'); t.focus(); t.value = ${J(SHA)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`(() => { window.__urgent = []; new MutationObserver((ms) => { for (const m of ms) for (const n of m.addedNodes) window.__urgent.push(n.textContent); }).observe(document.querySelector('[data-announcer=urgent]'), { childList: true, subtree: true }); return true; })()`);
    await app.run(`(document.querySelector('.th #msg').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })), true)`);
    const looks = await app.until(`document.querySelector('.cmp .um-secret-cg p')?.textContent`, 10_000);
    assert.equal(await app.run(`document.querySelector('.um-secret-cg').getAttribute('role')`), null, "the guard is no alert");
    await app.until(`window.__urgent.includes(${J(looks)})`, 5_000).catch(async () => assert.fail(`said at once: ${J(await app.run(`window.__urgent`))}`));
    assert.deepEqual(await app.run(liveIn(".cmp")), [], "still no live region in the composer");
    assert.deepEqual(await app.run(liveWithControls(".th, .cmp")), [], "its buttons are in no live region");

    step("a modal open over the guard: the composer and the guard's buttons are inert");
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(isOpen, 15_000);
    await app.until(`${inert(`document.querySelector('.cmp')`)} && ${inert(`document.querySelector('.um-secret-cg .u-btn')`)}`, 5_000).catch(async () =>
      assert.fail(`the composer is inert behind the modal; live in it ${J(await app.run(liveIn(".cmp")))}`),
    );
    await key(app, "Escape", 27);
    await app.until(`!${isOpen}`, 5_000);
  } finally {
    await app.close();
  }
});
