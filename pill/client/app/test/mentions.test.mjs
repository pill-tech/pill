// Tags in the composer, against a real hub: @ in a project's discussion lists the project's roles, @ in a thread
// outside any project lists the models, and either lists the projects it can see under a group of their own; the keyboard moves through the list and takes a tag without sending, the
// tag is drawn once, a capsule under its own letters in the field, and what is sent carries the tags as data, drawn in the message
// as chips with no id. At the phone's width the list fits the screen with rows a thumb can take.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { chipName, chipOf, closePicker, openPicker, pickRow } from "./model-picker-ui.mjs";

const J = JSON.stringify;
// The @ list as it was, tags alone: drawn only on a hub that does not offer the redesigned composer, whose list also cites
// threads, outcomes and tasks (composer-ux-v2.test.mjs). The hubs of the tests that read the list whole are told to leave that out.
const OLDER = { PILL_HUB_FEATURES: "-composer_ux_v2" };
const step = (what) => console.log(`step: ${what}`);
/** Types the field's words as a keyboard does: the field emptied, then each word inserted at the caret. */
async function typed(app, value) {
  await app.run(`(() => {
    const t = document.querySelector('#msg');
    t.focus();
    (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, '') : (t.value = ''));
    t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' }));
    return true;
  })()`);
  await app.send("Input.insertText", { text: value });
  return true;
}
/** What the field and the list are, when a step does not come. */
const state = `(() => {
  const t = document.querySelector('#msg');
  const c = document.querySelector('[data-slot=trigger-menu-content]');
  return JSON.stringify({ value: t?.value, slot: t?.getAttribute('data-slot'), controls: t?.getAttribute('aria-controls'), focused: document.activeElement === t, caret: t?.selectionStart,
    content: c ? [...c.attributes].map((a) => a.name + '=' + a.value).join(' ') : null, options: c?.querySelectorAll('[role=option]').length ?? 0 });
})()`;
const options = `[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]:not([hidden])')].map((o) => o.querySelector('.pkn')?.textContent ?? '')`;
/** The options listed under the group headed `label` (Roles, Models, Projects), as they read. */
const optionsIn = (label) =>
  `[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden])')].filter((g) => g.querySelector('.mng-lbl')?.textContent === ${JSON.stringify(label)}).flatMap((g) => [...g.querySelectorAll('[role=option]:not([hidden])')])`;
const namesIn = (label) => `(${optionsIn(label)}).map((o) => o.querySelector('.pkn')?.textContent ?? '')`;
const groups = `[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden]) .mng-lbl')].map((l) => l.textContent)`;
const listOpen = `!!document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
/**
 * The words under each capsule drawn in the field, in order: every letter whose middle is on it, less the 1px it stands
 * past its tag at either end (a part of the space beside it). A capsule is the tag as
 * it was written, whole, and nothing beside it; one cut over two lines is two.
 */
const tagged = `(() => {
  const t = document.querySelector('#msg');
  const caps = [...t.closest('.rte-w').querySelectorAll('.rte-tag')].map((e) => { const r = e.getBoundingClientRect(); return { left: r.left + 1, right: r.right - 1, top: r.top, bottom: r.bottom }; });
  const out = caps.map(() => '');
  const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT);
  for (let n; (n = w.nextNode()); ) for (let i = 0; i < n.length; i++) {
    const g = document.createRange();
    g.setStart(n, i), g.setEnd(n, i + 1);
    const b = g.getBoundingClientRect(), x = (b.left + b.right) / 2, y = (b.top + b.bottom) / 2;
    const k = b.width ? caps.findIndex((c) => x >= c.left && x <= c.right && y >= c.top && y <= c.bottom) : -1;
    if (k >= 0) out[k] += n.data[i];
  }
  return out;
})()`;
/** Waits for the capsules drawn to be exactly these. */
const drawnAs = (app, tags) => app.until(`JSON.stringify(${tagged}) === ${J(J(tags))}`, 5_000).catch(async (e) => { throw new Error(`${e.message}: drawn ${J(await app.run(tagged))}, not ${J(tags)}`); });
/** Nothing above the field says a tag a second time. */
const NO_STRIP = `!document.querySelector('.cmp [aria-label=Tagged], .cmp > .mns')`;
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;

async function key(app, key, code = key) {
  const keyCode = { Enter: 13, Tab: 9, Escape: 27, ArrowDown: 40, ArrowUp: 38, Backspace: 8 }[key] ?? 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
}

/** Takes the row named `name` under the group headed `label` with the pointer: a press takes its own row, whichever the keys have highlighted. */
async function pressOption(app, label, name) {
  const at = await app.run(`(() => { const o = (${optionsIn(label)}).find((o) => o.querySelector('.pkn')?.textContent === ${J(name)}); const r = o.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", buttons: 0, clickCount: 1 });
}

/** Makes a role of `name` in `project`, as the member does. */
async function roleIn(app, project, name) {
  const made = await app.run(`__pill.the().send("role.create", { scope: { kind: "project", project: ${J(project)} }, name: ${J(name)}, model: "Opus 5.5", harness: "claude-code", effort: "High" }).answer`);
  assert.ok(made?.ok, J(made));
}

/**
 * A new discussion of `project`, or with none a new thread, its own composer up: never the one of the screen it leaves,
 * which has a field of the same name and stays a moment, going away under what is typed next.
 */
async function startNew(app, project) {
  await app.run(`__pill.go(${J({ project, screen: { kind: "new" } })})`);
  await app.until(`!!document.querySelector('.th.fresh > .cmp #msg') && document.querySelector('.th.fresh #nt-t')?.textContent === ${J(project ? "New discussion" : "New thread")}`);
}

async function discussionOf(app) {
  const project = app.world.projects[0];
  await startNew(app, project);
  return project;
}

test("@ tags a project's roles in its discussion, and a model in a thread outside any project", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ signal: t.signal }));
  try {
    await app.run(spy);
    step("a discussion lists its project's roles");
    await discussionOf(app);
    // Typing @ is the way in: the toolbar has no @ button.
    assert.equal(await app.run(`document.querySelectorAll('.comp-t .tools :is([aria-label^="Tag a"],:has(use[href="#i-at"]))').length`), 0);
    await typed(app, "Have @");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    const roles = await app.run(namesIn("Roles"));
    for (const name of ["Hive", "Workhorse", "Review", "Deploy"]) assert.ok(roles.includes(name), J(roles));
    assert.ok(!roles.includes("Opus 5.5"), "no model in a project's list: " + J(roles));
    const aria = await app.run(`(() => { const t = document.querySelector('#msg'), l = document.querySelector('[data-slot=trigger-menu-content] [role=listbox]'); return { controls: t.getAttribute('aria-controls'), list: l?.id, options: l?.querySelectorAll('[role=option]').length }; })()`);
    assert.ok(aria.list && aria.controls === aria.list && aria.options >= 4, J(aria));
    // Each role leads with its harness's mark (a Pill Pal on a hub without capsules): never a bare dot, never an id.
    const text = await app.run(`document.querySelector('[data-slot=trigger-menu-content]').textContent`);
    assert.ok(!/rol_|·/.test(text), text);
    assert.ok(await app.run(`(${optionsIn("Roles")}).every((o) => { const a = o.querySelector('.mnm > .ab-av'); return a && a.classList.contains('cft-mark') && a.offsetHeight === 24; })`), "each role's harness mark: the demo's hub offers capsules, so no Pill Pals");

    step("typing narrows the list; the arrows move and Enter takes the tag without sending");
    await typed(app, "Have @Revi");
    await app.until(`(${options}).length === 1 && (${options})[0] === 'Review'`);
    // The others are out of sight, not only out of the count.
    assert.equal(await app.run(`[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]')].filter((o) => o.getBoundingClientRect().height > 0).length`), 1);
    await typed(app, "Have @");
    await app.until(`(${options}).length > 3`);
    await key(app, "ArrowDown");
    await app.until(`!!document.querySelector('#msg').getAttribute('aria-activedescendant')`);
    const highlighted = await app.run(`document.getElementById(document.querySelector('#msg').getAttribute('aria-activedescendant'))?.querySelector('.pkn')?.textContent`);
    assert.ok(highlighted, "the arrow highlights an option");
    await typed(app, "Have @Rev");
    await app.until(`(${options})[0] === 'Review'`);
    const before = await app.run(`window.__sent.length`);
    await key(app, "Enter");
    await app.until(`document.querySelector('#msg').value === 'Have @Review '`);
    await app.until(`!(${listOpen})`);
    assert.equal(await app.run(`window.__sent.length`), before, "taking a tag sends nothing");
    await drawnAs(app, ["@Review"]);
    assert.ok(await app.run(NO_STRIP), "drawn once, where it was written");

    step("Escape closes the list and keeps the words; a name nobody has closes it");
    await typed(app, "Have @Review and @");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    await key(app, "Escape");
    await app.until(`!(${listOpen})`);
    assert.equal(await app.run(`document.querySelector('#msg').value`), "Have @Review and @");
    await typed(app, "Have @Review and @zzzz");
    await new Promise((r) => setTimeout(r, 200));
    assert.equal(await app.run(listOpen), false);

    step("sent, the discussion's message carries the role as data and draws it as a chip");
    await typed(app, "Have @Review check the press kit");
    await drawnAs(app, ["@Review"]);
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.mentions?.length)`, 15_000);
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.mentions?.length)[1]`);
    assert.equal(sent.text, "Have @Review check the press kit");
    assert.equal(sent.mentions.length, 1);
    assert.equal(sent.mentions[0].kind, "role");
    assert.equal(sent.mentions[0].name, "Review");
    assert.match(sent.mentions[0].role, /^rol_/);
    await app.until(`[...document.querySelectorAll('.me .mnt')].some((t) => t.lastElementChild.textContent.trim() === '@Review')`, 20_000).catch(async (e) => {
      const seen = await app.run(`JSON.stringify({ hash: location.hash, me: [...document.querySelectorAll('.me')].map((m) => m.innerHTML.slice(0, 300)), queued: document.querySelectorAll('.qs .qr').length })`);
      throw new Error(`${e.message}: ${seen}`);
    });
    const bubble = await app.run(`[...document.querySelectorAll('.me')].find((m) => m.querySelector('.mnt'))?.textContent ?? ''`);
    assert.ok(bubble.includes("check the press kit") && !/rol_|"kind"|·/.test(bubble), bubble);

    step("outside any project the list is the models, each with its harness");
    await startNew(app, null);
    await typed(app, "@");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    assert.equal(await app.run(`document.querySelector('#msg').value`), "@");
    const models = await app.run(namesIn("Models"));
    for (const name of ["Haiku 5.5", "Sonnet 5.5"]) assert.ok(models.includes(name), J(models));
    assert.ok(!models.includes("Review"), J(models));
    // Off ones are not offered: Opus 5.5 (no account serves it), and Codex's models, Codex being on OpenRouter, which is off.
    assert.ok(!models.includes("Opus 5.5") && !models.some((n) => n.startsWith("GPT")), J(models));
    step("OpenRouter on, Codex runs on it: its models are offered");
    await app.run(`__pill.the().send('account.turn_on', { account: 'OpenRouter' }).answer.then(() => true)`);
    await typed(app, "@");
    await app.until(`(${options}).includes('GPT-6 Sol')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(options))}`); });
    assert.ok(!(await app.run(options)).includes("Opus 5.5"));
    assert.ok(await app.run(`(${optionsIn("Models")}).every((o) => o.querySelector('.pg') && o.querySelector('.pka')?.textContent)`), "each model shows its harness's mark and name");
    const harnesses = await app.run(`[...new Set((${optionsIn("Models")}).map((o) => o.querySelector('.pka').textContent))]`);
    assert.ok(harnesses.includes("Claude") && harnesses.includes("ChatGPT") && !harnesses.some((h) => ["claude-code", "codex"].includes(h)), J(harnesses));
    // Matched by harness too: by its name, and by its id.
    for (const by of ["@chatgpt", "@codex"]) {
      await typed(app, by);
      await app.until(`(${options}).length >= 2 && (${options}).every((n) => n.startsWith('GPT'))`);
    }
    await typed(app, "@claude-code");
    await app.until(`(${options}).includes('Haiku 5.5') && !(${options}).some((n) => n.startsWith('GPT'))`);
    await typed(app, "Compare @GPT-6 S");
    await app.until(`(${options})[0] === 'GPT-6 Sol'`);
    await key(app, "Tab");
    await app.until(`document.querySelector('#msg').value === 'Compare @GPT-6 Sol '`);

    step("a tag is its words: a letter taken off it and it is none, whole again and it is one");
    await drawnAs(app, ["@GPT-6 Sol"]);
    for (let i = 0; i < 2; i++) {
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    }
    await app.until(`document.querySelector('#msg').value === 'Compare @GPT-6 So'`);
    await app.until(`!(${tagged}).includes('@GPT-6 Sol')`);
    await key(app, "Escape");
    await typed(app, "Compare @GPT-6 Sol");
    await drawnAs(app, ["@GPT-6 Sol"]);
    await key(app, "Escape");
    await typed(app, "Ask @Haiku 5.5 and @Sonnet 5.5 to compare");
    await drawnAs(app, ["@Haiku 5.5", "@Sonnet 5.5"]);
    await typed(app, "Ask @Haiku 5. and @Sonnet 5.5 to compare");
    await drawnAs(app, ["@Sonnet 5.5"]);

    step("sent, the thread's message carries the model with its harness");
    // The thread runs on a model an account serves, picked as a member picks it, so its turn starts.
    await openPicker(app, chipOf(".comp"));
    await pickRow(app, "Sonnet 5.5");
    await app.until(`${chipName(chipOf(".comp"))} === 'Sonnet 5.5'`);
    // A model with efforts keeps the picker open on its dock: Escape closes it.
    await closePicker(app);
    await typed(app, "Ask @Haiku 5.5 and @Sonnet 5.5 to compare");
    await app.run(`document.querySelector('.comp .snd').click()`);
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.mentions?.some((m) => m.kind === 'model'))`, 15_000);
    const asks = await app.run(`window.__sent.filter(([n, a]) => n === 'thread.send' && a.mentions?.some((m) => m.kind === 'model')).at(-1)[1]`);
    assert.deepEqual(asks.mentions, [
      { kind: "model", model: "Haiku 5.5", harness: "claude-code" },
      { kind: "model", model: "Sonnet 5.5", harness: "claude-code" },
    ]);
    await app.until(`[...document.querySelectorAll('.me .mnt')].map((t) => t.lastElementChild.textContent.trim()).join() === '@Haiku 5.5,@Sonnet 5.5'`, 20_000).catch(async (e) => {
      const seen = await app.run(`JSON.stringify({ hash: location.hash, me: [...document.querySelectorAll('.me')].map((m) => m.innerHTML.slice(0, 400)), queued: [...document.querySelectorAll('.qs .qt')].map((q) => q.textContent), head: document.querySelector('.thh')?.textContent?.slice(0, 200) })`);
      throw new Error(`${e.message}: ${seen}`);
    });
    assert.ok(await app.run(`[...document.querySelectorAll('.me .mnt')].every((t) => t.querySelector('.pg'))`), "a model's tag leads with its harness's mark");
  } finally {
    await app.close();
  }
});

test("@ lists the projects under their own group, in a discussion and outside any project; a sent tag opens its project", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ signal: t.signal }));
  try {
    await app.run(spy);
    step("a discussion lists Roles, then Projects, each project under its own icon");
    const here = await discussionOf(app);
    await typed(app, "Ask @");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    await app.until(`(${groups}).join() === 'Roles,Projects'`).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(groups))}`); });
    const projects = await app.run(namesIn("Projects"));
    for (const name of ["Harbor launch", "Security report", "Field notes"]) assert.ok(projects.includes(name), J(projects));
    assert.ok(await app.run(`(${optionsIn("Projects")}).every((o) => o.querySelector('.mnm > .mnp-ic'))`), "each project leads with its own icon");
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Roles and projects");
    const text = await app.run(`document.querySelector('[data-slot=trigger-menu-content]').textContent`);
    assert.ok(!/prj_|rol_/.test(text), text);

    step("typing narrows the groups: one with nothing left is hidden, heading and all");
    await typed(app, "Ask @Security");
    await app.until(`(${groups}).join() === 'Projects' && (${options}).join() === 'Security report'`).catch(async (e) => {
      throw new Error(`${e.message}: ${J({ groups: await app.run(groups), options: await app.run(options) })}`);
    });
    assert.equal(await app.run(`[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng')].filter((g) => g.getBoundingClientRect().height > 0).length`), 1);
    await key(app, "Enter");
    await app.until(`document.querySelector('#msg').value === 'Ask @Security report '`);
    await drawnAs(app, ["@Security report"]);
    assert.ok(await app.run(NO_STRIP), "drawn once, where it was written");

    step("sent, the message carries the project as data and draws it as a pill that opens it");
    await typed(app, "Ask @Security report about the audit");
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.mentions?.some((m) => m.kind === 'project'))`, 15_000);
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.mentions?.some((m) => m.kind === 'project'))[1]`);
    assert.equal(sent.mentions.length, 1);
    assert.equal(sent.mentions[0].kind, "project");
    assert.equal(sent.mentions[0].name, "Security report");
    assert.match(sent.mentions[0].project, /^prj_/);
    const target = sent.mentions[0].project;
    assert.notEqual(target, here);
    await app.until(`!!document.querySelector('.me button.mnt-btn[data-kind=project]')`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`JSON.stringify([...document.querySelectorAll('.me')].map((m) => m.innerHTML.slice(0, 300)))`)}`);
    });
    assert.equal(await app.run(`document.querySelector('.me .mnt-btn').lastElementChild.textContent.trim()`), "@Security report");
    assert.ok(await app.run(`!!document.querySelector('.me .mnt-btn > .mnp-ic')`));
    // The pill's name sits on the line of the words around it (within two pixels), not lifted by its icon.
    // Each line's baseline is marked by an empty inline-block (one sits on the baseline): one in the name, one after.
    const lift = await app.run(`(() => {
      const pill = document.querySelector('.me .mnt-btn'), name = pill.lastElementChild;
      const mark = () => Object.assign(document.createElement('span'), { style: 'display:inline-block;width:0;height:0' });
      const inName = mark(), after = mark();
      name.append(inName);
      pill.after(after);
      const off = Math.abs(inName.getBoundingClientRect().top - after.getBoundingClientRect().top);
      inName.remove();
      after.remove();
      return off;
    })()`);
    assert.ok(lift <= 2, `the pill's name is ${lift}px off the line`);

    step("a project removed since (or no longer seen here) reads as words alone: no button, nowhere to open");
    // The copy is told the row is gone as the worker tells it of any row removed: `null` for the row watched.
    const gone = (value) => `(() => {
      const p = __pill.the(), w = p.watched.get(${J(`r:project:${target}`)});
      if (!w) return false;
      window.__projectRow ??= w.value;
      p.take({ sub: w.sub, value: ${value} });
      return true;
    })()`;
    assert.ok(await app.run(gone("null")), "the tagged project's row is watched");
    await app.until(`!document.querySelector('.me button.mnt-btn[data-kind=project]') && !!document.querySelector('.me span.mnt[data-kind=project]')`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`JSON.stringify([...document.querySelectorAll('.me')].map((m) => m.innerHTML.slice(0, 300)))`)}`);
    });
    const plain = await app.run(`(() => { const t = document.querySelector('.me span.mnt[data-kind=project]'); return { tag: t.tagName, cls: t.className, name: t.lastElementChild.textContent.trim(), inButton: !!t.closest('button'), title: t.getAttribute('title') }; })()`);
    assert.deepEqual(plain, { tag: "SPAN", cls: "mnt", name: "@Security report", inButton: false, title: null }, J(plain));
    const before = await app.run(`location.hash`);
    await app.run(`document.querySelector('.me span.mnt[data-kind=project]').click()`);
    await new Promise((r) => setTimeout(r, 500));
    const after = await app.run(`location.hash`);
    assert.equal(after, before, "a removed project's pill opens nothing");
    assert.ok(!after.startsWith(`#/p/${target}`), after);
    // Seen again, it opens again.
    assert.ok(await app.run(gone("window.__projectRow")));
    await app.until(`!!document.querySelector('.me button.mnt-btn[data-kind=project]')`, 10_000);
    await app.run(`document.querySelector('.me .mnt-btn').click()`);
    await app.until(`location.hash.startsWith(${J(`#/p/${target}`)})`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`location.hash`)}`);
    });

    step("outside any project: Models, then Projects");
    await startNew(app, null);
    await typed(app, "@");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    await app.until(`(${groups}).join() === 'Models,Projects'`).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(groups))}`); });
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Models and projects");
    assert.ok((await app.run(namesIn("Projects"))).includes("Harbor launch"));
    await key(app, "Escape");
  } finally {
    await app.close();
  }
});

test("a tag picked from the list keeps its words; backspaced away, the longer name typed by hand is the tag", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ signal: t.signal }));
  try {
    await app.run(spy);
    const project = await discussionOf(app);
    // A role whose name starts a project's: picked, `@Security report` reads the role; typed by hand, the project.
    await roleIn(app, project, "Security");
    const why = async (e) => new Error(`${e.message}: ${J({ state: await app.run(state), groups: await app.run(groups), options: await app.run(options), drawn: await app.run(tagged) })}`);

    step("picked from the list, @Security is the role, and stays so with words typed after it");
    await typed(app, "Ask @Securit");
    await app.until(`(${groups}).join() === 'Roles,Projects' && (${options}).join() === 'Security,Security report'`, 15_000).catch(async (e) => { throw await why(e); });
    await pressOption(app, "Roles", "Security");
    await app.until(`document.querySelector('#msg').value === 'Ask @Security '`).catch(async (e) => { throw await why(e); });
    await drawnAs(app, ["@Security"]);
    await app.until(`document.activeElement === document.querySelector('#msg') && !(${listOpen})`).catch(async (e) => { throw await why(e); });
    await app.send("Input.insertText", { text: "report on login" });
    await app.until(`document.querySelector('#msg').value === 'Ask @Security report on login'`).catch(async (e) => { throw await why(e); });
    await new Promise((r) => setTimeout(r, 200));
    assert.deepEqual(await app.run(tagged), ["@Security"], "the pick holds with words typed after it");

    step("backspaced into, the pick goes: @Security report typed by hand is the project");
    await typed(app, "Ask @Securit");
    await app.until(`document.querySelector('#msg').value === 'Ask @Securit'`);
    if (await app.run(listOpen)) await key(app, "Escape");
    await app.until(`!(${listOpen})`);
    await typed(app, "Ask @Security report on login");
    await drawnAs(app, ["@Security report"]);
    if (await app.run(listOpen)) await key(app, "Escape");
    await app.until(`!(${listOpen})`);
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.mentions?.length)`, 15_000);
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.mentions?.length)[1]`);
    assert.equal(sent.text, "Ask @Security report on login");
    assert.deepEqual(sent.mentions.map((m) => [m.kind, m.name]), [["project", "Security report"]], J(sent.mentions));
  } finally {
    await app.close();
  }
});

test("a tag backspaced into and picked again as a longer name is the one picked: @Sec, Backspace, then @Security", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ signal: t.signal }));
  try {
    await app.run(spy);
    const project = await discussionOf(app);
    // Two roles, one name starting the other, and a project starting both (beside the seed's own, e.g. Secops): each
    // pick is the tag it names.
    await roleIn(app, project, "Sec");
    await roleIn(app, project, "Security");
    const why = async (e) => new Error(`${e.message}: ${J({ state: await app.run(state), groups: await app.run(groups), options: await app.run(options), drawn: await app.run(tagged) })}`);

    step("@Sec picked from the list");
    await typed(app, "Ask @Sec");
    await app.until(`['Sec', 'Security'].every((n) => (${namesIn("Roles")}).includes(n)) && (${namesIn("Projects")}).join() === 'Security report'`, 15_000).catch(async (e) => { throw await why(e); });
    await pressOption(app, "Roles", "Sec");
    await app.until(`document.querySelector('#msg').value === 'Ask @Sec '`).catch(async (e) => { throw await why(e); });
    await drawnAs(app, ["@Sec"]);
    await app.until(`document.activeElement === document.querySelector('#msg') && !(${listOpen})`).catch(async (e) => { throw await why(e); });

    step("a real Backspace opens the list again on the same @, and @Security is picked from it");
    await key(app, "Backspace");
    await app.until(`document.querySelector('#msg').value === 'Ask @Sec' && (${listOpen}) && (${namesIn("Roles")}).includes('Security')`).catch(async (e) => { throw await why(e); });
    await pressOption(app, "Roles", "Security");
    await app.until(`document.querySelector('#msg').value === 'Ask @Security '`).catch(async (e) => { throw await why(e); });
    await app.until(`document.activeElement === document.querySelector('#msg') && !(${listOpen})`).catch(async (e) => { throw await why(e); });

    step("the words after it stay words: the tag is the role picked, never the project its name starts");
    await app.send("Input.insertText", { text: "report on login" });
    await app.until(`document.querySelector('#msg').value === 'Ask @Security report on login'`).catch(async (e) => { throw await why(e); });
    await new Promise((r) => setTimeout(r, 200));
    assert.deepEqual(await app.run(tagged), ["@Security"], "the pick of @Security holds");
    if (await app.run(listOpen)) await key(app, "Escape");
    await app.until(`!(${listOpen})`);
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.mentions?.length)`, 15_000);
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.mentions?.length)[1]`);
    assert.equal(sent.text, "Ask @Security report on login");
    assert.deepEqual(sent.mentions.map((m) => [m.kind, m.name]), [["role", "Security"]], J(sent.mentions));
  } finally {
    await app.close();
  }
});

test("at the phone's width the @ list fits the screen, its rows a thumb can take, in both modes", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ width: 390, height: 844, signal: t.signal }));
  try {
    await discussionOf(app);
    for (const mode of ["ink", "paper"]) {
      await app.run(`document.querySelector('.scr')?.setAttribute('data-mode', ${J(mode)})`);
      await typed(app, "Ask @");
      await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
      // Measured once it has opened: it rises into place from a step below.
      await app.until(`!document.querySelector('[data-slot=trigger-menu-content][data-starting-style]')`);
      await new Promise((r) => setTimeout(r, 250));
      const box = await app.run(`(() => {
        const c = document.querySelector('[data-slot=trigger-menu-content]').getBoundingClientRect();
        const rows = [...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]')].map((o) => o.offsetHeight);
        const bg = getComputedStyle(document.querySelector('[data-slot=trigger-menu-content]')).backgroundColor;
        return { left: c.left, right: c.right, top: c.top, bottom: c.bottom, vw: innerWidth, vh: innerHeight, rows, bg };
      })()`);
      assert.ok(box.left >= 0 && box.right <= box.vw && box.top >= 0 && box.bottom <= box.vh, J(box));
      assert.ok(box.rows.length > 0 && box.rows.every((h) => h >= 44), J(box));
      assert.ok(!/rgba\(0, 0, 0, 0\)/.test(box.bg), `the list has its own ground in ${mode}: ${box.bg}`);
      await key(app, "Enter");
      await app.until(`(${tagged}).length === 1 && document.querySelector('#msg').value === 'Ask ' + (${tagged})[0] + ' '`).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(tagged))} ${await app.run(state)}`); });
      // The capsule stands on the screen, in the field, on a ground of its own that tells it from the words beside it.
      const cap = await app.run(`(() => { const e = document.querySelector('#msg').closest('.rte-w').querySelector('.rte-tag'), r = e.getBoundingClientRect(), f = document.querySelector('form.comp').getBoundingClientRect(); return { l: r.left - f.left, r: f.right - r.right, h: r.height, radius: getComputedStyle(e).borderTopLeftRadius, bg: getComputedStyle(e).backgroundColor, box: getComputedStyle(document.querySelector('form.comp')).backgroundColor }; })()`);
      assert.ok(cap.l >= 8 && cap.r >= 8 && cap.h >= 16, `${mode}: ${J(cap)}`);
      assert.ok(cap.radius === "999px" && cap.bg !== cap.box && !/rgba\(0, 0, 0, 0\)/.test(cap.bg), `${mode}: ${J(cap)}`);
    }
  } finally {
    await app.close();
  }
});

/** The capsules against the field: each's box, the field's, and whether a press on it lands in the words. */
const capBoxes = `(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom }; };
  const t = document.querySelector('#msg');
  return { field: box(t), wide: box(document.querySelector('form.comp')), caps: [...t.closest('.rte-w').querySelectorAll('.rte-tag')].map((e) => { const r = e.getBoundingClientRect(); const hit = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2); return { ...box(e), words: !!hit?.closest('#msg') }; }) };
})()`;
const overlaps = (a, b) => a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5;
const FINGER = [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }];

test("four tags in a line of words, wrapped or not: each its own capsule in the field, none over another, a press on one still in the words", async (t) => {
  for (const [width, height, phone] of [[375, 667, true], [390, 844, true], [834, 1194, false], [1440, 900, false]]) {
    const touch = width < 1440;
    const app = await openApp({ width, height, hover: !touch, signal: t.signal });
    try {
      if (touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: FINGER });
      }
      await discussionOf(app);
      for (const mode of ["ink", "paper"]) {
        const where = `${width}x${height} ${touch ? "coarse" : "mouse"} ${mode}`;
        await app.run(`document.querySelector('.scr')?.setAttribute('data-mode', ${J(mode)})`);
        await typed(app, "Have @Hive @Workhorse @Review @Deploy look");
        await drawnAs(app, ["@Hive", "@Workhorse", "@Review", "@Deploy"]);
        const m = await app.run(capBoxes);
        assert.equal(await app.run(`!!document.querySelector('.app.phn')`), phone, where);
        for (const [i, c] of m.caps.entries()) {
          assert.ok(c.l >= m.wide.l && c.r <= m.wide.r && c.t >= m.field.t - 1 && c.b <= m.field.b + 1, `in the box: ${where}: ${J(m)}`);
          assert.ok(c.words, `a press on tag ${i} puts the caret in it: ${where}: ${J(m)}`);
          for (const d of m.caps.slice(i + 1)) assert.ok(!overlaps(c, d), `none over another: ${where}: ${J(m)}`);
        }
        // Typed on: the capsules stay under their own words.
        await app.send("Input.insertText", { text: " over it, then @Review again" });
        await drawnAs(app, ["@Hive", "@Workhorse", "@Review", "@Deploy", "@Review"]);
      }
    } finally {
      await app.close();
    }
  }
});

test("a draft scrolled in its box takes its capsules with it, and one out of sight is never drawn over the controls", async (t) => {
  const app = await openApp({ width: 375, height: 667, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: FINGER });
    await discussionOf(app);
    const lines = ["Have @Review look over the launch notes"];
    for (let i = 2; i <= 30; i++) lines.push(`line ${i} of the draft`);
    lines.push("and @Deploy after");
    await typed(app, lines.join("\n"));
    await drawnAs(app, ["@Review", "@Deploy"]);
    const at = `(() => { const t = document.querySelector('#msg'); return [t.scrollTop, t.scrollHeight - t.clientHeight]; })()`;
    assert.ok((await app.run(at))[1] > 100, `a draft past its box: ${J(await app.run(at))}`);
    for (const top of [0, 60, 100_000]) {
      await app.run(`(document.querySelector('#msg').scrollTop = ${top}, true)`);
      await drawnAs(app, ["@Review", "@Deploy"]);
    }
    // Their layer is cut to the field's own box, which ends above the row of controls.
    const layer = await app.run(`(() => { const l = document.querySelector('#msg').closest('.rte-w').querySelector('.rte-tags'); const r = l.getBoundingClientRect(), b = document.querySelector('form.comp > .comp-bar').getBoundingClientRect(); return { cut: getComputedStyle(l).overflow, foot: r.bottom, bar: b.top, events: getComputedStyle(l).pointerEvents }; })()`);
    assert.ok(layer.cut === "hidden" && layer.foot <= layer.bar + 1 && layer.events === "none", J(layer));
  } finally {
    await app.close();
  }
});

test("on a tablet with a finger the @ list's rows are a thumb's size", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ width: 834, height: 1194, signal: t.signal }));
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
    await app.until(`matchMedia('(pointer: coarse)').matches`);
    await discussionOf(app);
    await typed(app, "Ask @");
    await app.until(listOpen).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(state)}`); });
    await app.until(`(${groups}).join() === 'Roles,Projects'`);
    // Measured once it has opened (it rises into place, scaled a little), and by layout, not by its drawn box.
    await app.until(`!document.querySelector('[data-slot=trigger-menu-content][data-starting-style]')`);
    await new Promise((r) => setTimeout(r, 250));
    const rows = await app.run(`[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]:not([hidden])')].map((o) => o.offsetHeight)`);
    assert.ok(rows.length > 0 && rows.every((h) => h >= 44), J(rows));
    await key(app, "Enter");
    await app.until(`(${tagged}).length === 1`);
  } finally {
    await app.close();
  }
});

/**
 * Where the @ list and the composer's box are: the composer's host (`.cmp`, its ground and padding), its box (`.comp`),
 * the open @ list and, on the project page, its header (`.mh`), rounded to a tenth.
 */
const lineUp = `(() => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: Math.round(r.left * 10) / 10, t: Math.round(r.top * 10) / 10, b: Math.round(r.bottom * 10) / 10 }; };
  const t = document.querySelector('#msg'), cmp = t.closest('.cmp'), comp = t.closest('.comp'), c = getComputedStyle(cmp);
  const dk = cmp.parentElement.matches('.main.dk');
  return { host: cmp.parentElement.className, dk, cmp: box(cmp), comp: box(comp), mnp: box(document.querySelector('.mnp[data-open]')),
    mh: dk ? box(cmp.parentElement.querySelector(':scope > .mh')) : null, bg: c.backgroundColor, pad: parseFloat(c.paddingLeft), phn: !!document.querySelector('.app.phn') };
})()`;

test("the @ list lines up with the composer's box on every screen it is on, a tag in the words putting nothing over it, on a desktop, an iPad either way up and a phone", async (t) => {
  const devices = [["desktop", 1440, 900, false], ["ipad-portrait", 834, 1194, true], ["ipad-landscape", 1194, 834, true], ["phone", 390, 844, true]];
  const seen = [];
  const wrong = [];
  try {
    for (const [device, width, height, finger] of devices) {
      const app = await openApp({ width, height, hover: !finger, signal: t.signal });
      try {
        if (finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        const project = app.world.projects[0];
        // The project page and Home's threads are not drawn on a phone: a thread and a new discussion are its composers.
        // Each screen's composer by that screen alone: the one it leaves stays a moment, its field of the same name.
        const screens = [
          ["thread", { project, screen: { kind: "thread", id: app.world.threads[0] } }, ".th:not(.fresh,.home-th)>.cmp"],
          ["new discussion", { project, screen: { kind: "new" } }, ".th.fresh>.cmp"],
          ...(width <= 600 ? [] : [["project overview", { project, screen: { kind: "none" } }, ".main.dk>.cmp"], ["home threads", { project: null, screen: { kind: "none" } }, ".th.home-th>.cmp"]]),
        ];
        for (const mode of ["ink", "paper"]) {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
          assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${device}: a ${finger ? "finger" : "mouse"}`);
          for (const [where, place, host] of screens) {
            const at = `${device} ${mode} ${where}`;
            step(at);
            await app.run(`__pill.go(${J(place)})`);
            await app.until(`!!document.querySelector(${J(`${host} #msg`)})`, 15_000);
            await typed(app, "Ask @Field");
            await app.until(`${listOpen} && (${options}).includes('Field notes')`).catch(async (e) => { throw new Error(`${at}: ${e.message}: ${await app.run(state)}`); });
            await key(app, "Enter");
            await drawnAs(app, ["@Field notes"]);
            // A second @ after the tag: the list open over the words, measured against the box.
            await app.send("Input.insertText", { text: "and @" });
            await app.until(`${listOpen} && !document.querySelector('[data-slot=trigger-menu-content][data-starting-style]')`).catch(async (e) => { throw new Error(`${at}: ${e.message}: ${await app.run(state)}`); });
            await new Promise((r) => setTimeout(r, 250));
            const m = { where: at, ...(await app.run(lineUp)) };
            seen.push(m);
            const no = (what) => wrong.push(`${at}: ${what}`);
            if (!m.mnp) no("no @ list");
            else if (Math.abs(m.mnp.l - m.comp.l) > 0.5) no(`the @ list ${m.mnp.l} off the box's edge ${m.comp.l}`);
            if (!(await app.run(NO_STRIP))) no("a tag said a second time over the box");
            if (where === "project overview") {
              if (!m.dk) no(`the composer is not the project page's (${m.host})`);
              // One box: the host has no ground or padding of its own, the box on the header's edge.
              if (m.bg !== "rgba(0, 0, 0, 0)") no(`the composer's host has a ground of its own: ${m.bg}`);
              if (m.pad !== 0) no(`the composer's host is padded ${m.pad}`);
              if (!m.mh || Math.abs(m.comp.l - m.mh.l) > 0.5) no(`the box ${m.comp.l} off the header's edge ${m.mh?.l}`);
            }
            await key(app, "Escape");
            await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' })); return true; })()`);
            await app.until(`document.querySelector('#msg').value === '' && (${tagged}).length === 0`);
          }
        }
      } finally {
        await app.close();
      }
    }
  } finally {
    console.log(`geometry: ${J(seen)}`);
  }
  assert.deepEqual(wrong, [], J(seen));
});
