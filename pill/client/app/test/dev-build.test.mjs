// The app as `npm run dev` runs it: built with Solid's development runtime (NODE_ENV=development, Vite's
// `development` export conditions), whose checks throw where the production build stays quiet. A ref callback that
// registers a cleanup (CLEANUP_IN_FORBIDDEN_SCOPE) or makes an effect (PRIMITIVE_IN_EFFECT_CALLBACK) halts the
// whole app (REACTIVITY_HALTED) the moment its element is drawn. Started against a real hub, with every screen that
// had such a ref opened (the composer and its field, a connection's When to use, an ask's draft being edited, an ask's
// context before and after the renderer of its words is here, an ask's model picker) and then left, so each one's
// cleanup runs too.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const HUB = resolve(APP, "../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/** Solid's development-build diagnostics that throw, and the halt one thrown while drawing causes. */
const HALTS = /CLEANUP_IN_FORBIDDEN_SCOPE|PRIMITIVE_IN_EFFECT_CALLBACK|PRIMITIVE_IN_FORBIDDEN_SCOPE|REACTIVITY_HALTED/;

/** The app built as `npm run dev` serves it: Solid's development runtime, unminified. */
function devBuild() {
  const out = mkdtempSync(join(tmpdir(), "pill-app-dev-"));
  execFileSync(process.execPath, [resolve(APP, "node_modules/vite/bin/vite.js"), "build", "--mode", "development", "--outDir", out, "--emptyOutDir"], {
    cwd: APP,
    env: { ...process.env, NODE_ENV: "development" },
    stdio: ["ignore", "ignore", "inherit"],
  });
  return out;
}

test("the development build starts, draws the composer, a connection's When to use, an ask's draft, its context and its model picker, and never halts", { timeout: 480_000 }, async (t) => {
  let dist;
  let app;
  try {
    dist = devBuild();
    // It is the development runtime: its ref checks are in the bundle (the production one has none).
    const js = readdirSync(join(dist, "assets")).filter((f) => f.endsWith(".js")).map((f) => readFileSync(join(dist, "assets", f), "utf8")).join("\n");
    assert.ok(js.includes("CLEANUP_IN_FORBIDDEN_SCOPE") && js.includes("PRIMITIVE_IN_EFFECT_CALLBACK"), "the bundle carries Solid's development checks");
    app = await openApp({ dist, listen: true, signal: t.signal });
    const halted = () => app.said.filter((s) => HALTS.test(s.text));
    const check = (where) => assert.deepEqual(halted(), [], `${where}: ${J(app.said.filter((s) => s.level === "error").slice(0, 10), null, 1)}`);
    check("started");

    step("a thread opened: its composer, with the field, takes words");
    const project = app.world.projects[0];
    const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Dev build" }).answer`);
    assert.equal(made.ok, true, J(made));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(made.output.row.id)} } })`);
    // Never drawn: whether the runtime halted (and on what), or the page is somewhere else.
    await app.until(`!!document.querySelector('.th form.comp #msg')`, 15_000).catch(async (e) => {
      const at = await app.run(`({ hash: location.hash, th: !!document.querySelector('.th'), comp: !!document.querySelector('.th form.comp'), msg: !!document.querySelector('#msg') })`).catch((x) => String(x));
      throw new Error(`${e.message}\n${J(at)}\n${J(app.said.filter((s) => s.level === "error" || HALTS.test(s.text)).slice(0, 12).map((s) => String(s.text).slice(0, 400)), null, 1)}`);
    });
    await app.run(`(document.querySelector('.th form.comp #msg').focus(), true)`);
    await app.send("Input.insertText", { text: "still drawing" });
    await app.until(`document.querySelector('.th form.comp #msg').textContent.includes('still drawing')`);
    // The box's ref put its listeners on: the drop ring comes with a file dragged over and goes with a drag ended
    // anywhere (the window's `dragend` listener).
    await app.run(`(document.querySelector('.th form.comp').dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: (() => { const d = new DataTransfer(); d.items.add(new File(['x'], 'x.txt')); return d; })() })), true)`);
    await app.until(`!!document.querySelector('.th form.comp.drop')`);
    await app.run(`(window.dispatchEvent(new DragEvent('dragend')), true)`);
    await app.until(`!document.querySelector('.th form.comp.drop')`);
    check("the composer");

    step("a connection's page: When to use, fitted to its words, and fitted again when Reset puts them back");
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked);
    const out = cmd(app.hub, "connection.make", { name: "Deploy tool", runs_on: { on: "node", node: nodes[0].id }, backend: { type: "cli", program: "deployctl" }, use_when: "Default for staging deploys; skip for production.", declares: { reads: [], things: [], events: [], does: [], needs: [] } });
    assert.equal(out.ok, true, J(out));
    await app.run(`__pill.openSystem("Integrations", null, true)`);
    // Settings is a place: the legacy way in leads to `#/settings/integrations`, whose Connected tab lists it (as
    // integrations-ui.test.mjs's connRow finds it).
    const row = `[...(document.querySelector('.us-page #um-int-shelf[data-tab="connected"]')?.querySelectorAll('button.us-table-b, .us-rows > li > button.us-row') ?? [])].find((b) => (b.querySelector('.um-int-name')?.textContent ?? '').trim() === 'Deploy tool')`;
    await app.until(`!!${row}`, 15_000);
    await app.run(`${row}.click()`);
    const field = `document.querySelector('.us-page .dsu textarea')`;
    await app.until(`document.querySelector('.us-page #us-t')?.textContent === 'Deploy tool' && !!${field}`);
    await app.until(`(() => { const t = ${field}; return !!t.style.height && t.style.height !== 'auto' && t.scrollHeight <= t.clientHeight + 1; })()`);
    const fitted = await app.run(`${field}.getBoundingClientRect().height`);
    // A long rule typed grows it (typing fits it itself). Reset only changes the words the section holds: the field
    // shrinks back only through the section's effect, the one that used to be made in the ref.
    const LONG = Array.from({ length: 12 }, (_, i) => `Use it for staging deploys of service ${i + 1}; skip production.`).join(" ").slice(0, 480);
    await app.run(`(() => { const t = ${field}; t.focus(); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${J(LONG)}); t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' })); return true; })()`);
    await app.until(`${field}.getBoundingClientRect().height > ${fitted} + 10`);
    const reset = `[...document.querySelectorAll('.us-page .dsu button')].find((b) => b.textContent.trim() === 'Reset')`;
    await app.until(`!!${reset}`);
    await app.run(`${reset}.click()`);
    await app.until(`(() => { const t = ${field}; return t.value === 'Default for staging deploys; skip for production.' && Math.abs(t.getBoundingClientRect().height - ${fitted}) <= 1; })()`);
    check("When to use");
    // Left, back up to Integrations by the page's trail: the section goes, its watch with it.
    const back = `[...document.querySelectorAll('.us-page .u-bar .u-cr-a')].find((e) => e.textContent.trim() === 'Integrations')`;
    await app.until(`!!${back}`);
    await app.run(`${back}.click()`);
    await app.until(`!document.querySelector('.us-page .dsu textarea')`);
    check("When to use closed");

    step("an ask's draft, edited and split: each field, a new one too, gets its words");
    // In Focus, Needs you opens an ask on its own screen; the card with its draft editor is the one in its thread
    // (as app.test.mjs's drafts test opens it).
    const MORGAN = "Answer Morgan on the API change";
    const asked = rows(app.hub, "ask").find((a) => a.title === MORGAN && a.state === "open");
    assert.ok(asked, "the seeded ask with a draft");
    const where = rows(app.hub, "thread").find((t) => t.id === asked.thread);
    await app.run(`__pill.go({ project: ${J(where?.project ?? null)}, screen: { kind: "thread", id: ${J(asked.thread)} } })`);
    const card = `[...document.querySelectorAll('.main article.ask, .th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(MORGAN)})`;
    const fields = `[...(${card}?.querySelectorAll('textarea.dri') ?? [])]`;
    await app.until(`(() => { const c = ${card}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.drp.dri'); })()`, 20_000);
    const ORIGINAL = await app.run(`${card}.querySelector('.drp.dri').textContent.trim()`);
    await app.run(`[...${card}.querySelectorAll('.drb .lk')].find((b) => b.textContent.trim() === 'Edit').click()`);
    await app.until(`(${fields}).length === 1`);
    assert.equal(await app.run(`(${fields})[0].value`), ORIGINAL, "the field holds the draft as raised");
    // Split at the caret: a second field is drawn, and only its own effect puts its words in.
    await app.run(`(() => { const t = (${fields})[0]; t.focus(); t.setSelectionRange(10, 10); [...${card}.querySelectorAll('.drb .lk')].find((b) => b.textContent.trim() === 'Split').click(); return true; })()`);
    await app.until(`(${fields}).length === 2`);
    const words = await app.run(`(${fields}).map((t) => t.value)`);
    // A split trims the space at the caret: the two hold the draft between them, spaces aside.
    assert.equal(words.join("").replace(/\s+/g, ""), ORIGINAL.replace(/\s+/g, ""), `the two fields hold the draft between them: ${J(words)}`);
    assert.ok(words.every((w) => w.trim().length > 0), `every field holds its words: ${J(words)}`);
    check("the draft");

    step("an ask's context, drawn plain before the renderer of its words is here, and rendered once it is");
    // The card gives its context as a condition (`text={shareTold() ? "" : contextOf(a())}`), a getter that makes a memo
    // as it is read: read in the words' ref, or as they are painted, it halted the app with the context and the choices
    // under it never drawn. The renderer's own chunk is held, so the words are drawn by both ways there are.
    const TITLE = "Which day do we ship?";
    const raised = cmd(app.hub, "ask.raise", { thread: made.output.row.id, title: TITLE, context: "The venue closes on **Friday**.", parts: [{ id: "day", kind: "choice", question: "Which day?", options: [{ id: "thu", label: "Thursday", consequence: "A day to spare." }, { id: "fri", label: "Friday", consequence: "On the day." }], recommended: "thu" }] });
    assert.notEqual(raised.ok, false, J(raised));
    // Found by what it exports: the build shortens every other name.
    const renderer = readdirSync(join(dist, "assets")).filter((f) => f.endsWith(".js") && /\bexport\s*\{[^}]*\bcreateDomRenderer\b/.test(readFileSync(join(dist, "assets", f), "utf8")));
    assert.equal(renderer.length, 1, `the words' renderer is a chunk of its own: ${J(renderer)}`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(made.output.row.id)} } })`);
    const held = [];
    let holding = true;
    const release = (requestId) => app.send("Fetch.continueRequest", { requestId }).catch(() => {});
    app.on("Fetch.requestPaused", ({ requestId }) => (holding ? void held.push(requestId) : void release(requestId)));
    await app.send("Network.enable");
    await app.send("Network.setCacheDisabled", { cacheDisabled: true });
    await app.send("Fetch.enable", { patterns: [{ urlPattern: `*/assets/${renderer[0]}*` }] });
    await app.run(`(window.__before = true)`);
    await app.send("Page.reload");
    const shown = `[...document.querySelectorAll('.main article.ask, .th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(TITLE)})`;
    const lead = `${shown}?.querySelector('.alead .pz-w')`;
    const drawn = async (what, expression) =>
      app.until(expression, 20_000).catch(async (e) => {
        const at = await app.run(`({ hash: location.hash, card: ${shown}?.textContent ?? null, lead: ${lead}?.outerHTML ?? null })`).catch((x) => String(x));
        throw new Error(`${what}: ${e.message}\n${J(at)}\n${J(app.said.filter((s) => s.level === "error" || HALTS.test(s.text)).slice(0, 6).map((s) => String(s.text).slice(0, 400)), null, 1)}`);
      });
    const choices = `['Thursday', 'Friday'].every((w) => (${shown}?.textContent ?? '').includes(w))`;
    await drawn("the context, plain", `!window.__before && ${lead}?.classList.contains('plain') && ${lead}.textContent === 'The venue closes on **Friday**.' && ${choices}`);
    assert.ok(held.length > 0, "the renderer was held");
    check("an ask's context, plain");
    holding = false;
    await Promise.all(held.map(release));
    await drawn("the context, rendered", `!!${lead} && !${lead}.classList.contains('plain') && ${lead}.querySelector('strong, [data-markdown="strong"]')?.textContent === 'Friday' && ${lead}.textContent.trim() === 'The venue closes on Friday.' && ${choices}`);
    check("an ask's context, rendered");
    await app.send("Fetch.disable");

    step("an ask's model picker, opened: its box is sized with the Use default row its part allows");
    // The part gives that row's words as a condition (`clear={allowsClear(part) ? USE_DEFAULT() : undefined}`), a getter
    // that makes a memo as it is read: read from the box's ref, as it was sized, it halted the app as the picker opened.
    const WHICH = "Which model writes the notes?";
    const pick = cmd(app.hub, "ask.raise", { thread: made.output.row.id, title: WHICH, context: "For the release notes.", parts: [{ id: "model", kind: "model", question: "Which model?", allow_clear: true }] });
    assert.notEqual(pick.ok, false, J(pick));
    const chip = `[...document.querySelectorAll('.main article.ask, .th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(WHICH)})?.querySelector('.aki-model .u-mp-chip')`;
    await app.until(`(() => { const c = ${chip}; if (c) c.scrollIntoView({ block: 'center' }); return !!c; })()`, 20_000);
    await app.run(`${chip}.click()`);
    const box = `document.querySelector('.u-mp')`;
    await app.until(`Number(${box}?.style.getPropertyValue('--u-mp-rows')) > 0 && (${box}.querySelector('.u-mp-list')?.textContent ?? '').includes('Use default')`, 15_000).catch((e) => {
      check("an ask's model picker");
      throw e;
    });
    check("an ask's model picker");
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!${box}`, 5_000);
    check("an ask's model picker closed");

    step("each screen left (their cleanups run), and the app still answers");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    // The new discussion's own composer drawn; the threads' and the draft's fields gone.
    await app.until(`!!document.querySelector('.th.fresh form.comp #msg') && !document.querySelector('#th-title') && !document.querySelector('textarea.dri')`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(made.output.row.id)} } })`);
    await app.until(`!!document.querySelector('.th form.comp #msg')`, 15_000);
    check("left and back");
  } finally {
    await app?.close();
    if (dist) rmSync(dist, { recursive: true, force: true });
  }
});
